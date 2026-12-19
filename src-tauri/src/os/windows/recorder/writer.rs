//! A hardware MFT may block WriteSample instead of returning an HRESULT.
//! Keep a single in-flight sample and its immutable source. The same MTA
//! thread finishes that MP4 after its last write, even after a timeout.
use super::*;

pub(super) struct Sample {
    pub stream: u32,
    pub video: bool,
    pub bytes: Arc<Vec<u8>>,
    pub time: i64,
    pub duration: i64,
}

pub(super) enum Failure {
    Stop(String),
    Retry(String),
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        Self::Stop(error)
    }
}

// A driver may also accept input forever without producing another frame.
// Require both a nonempty queue and no output progress, not merely a low FPS.
#[derive(Default)]
struct Progress {
    last: Option<(u64, Instant)>,
}

impl Progress {
    fn stalled(&mut self, output: u64, queued: u32, now: Instant) -> bool {
        if queued == 0 {
            self.last = None;
        } else if let Some((_, start)) = self.last.filter(|(count, _)| *count == output) {
            return now.duration_since(start) >= Duration::from_secs(2);
        } else {
            self.last = Some((output, now));
        }
        false
    }
}

// Transfer the sole owner between MTA threads after BeginWriting. Never
// call the same Sink Writer concurrently from two different threads.
pub(super) struct Sink(IMFSinkWriter);
unsafe impl Send for Sink {}

impl Sink {
    fn write(&self, input: Sample) -> Result<(), Failure> {
        let bytes = &input.bytes;
        let len = u32::try_from(bytes.len()).map_err(|_| "帧数据不完整".to_string())?;
        unsafe {
            let buffer = MFCreateMemoryBuffer(len).map_err(|e| err("分配录制缓冲失败", e))?;
            let mut target = std::ptr::null_mut();
            buffer
                .Lock(&mut target, None, None)
                .map_err(|e| err("锁定录制缓冲失败", e))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            buffer.Unlock().map_err(|e| err("解锁录制缓冲失败", e))?;
            buffer
                .SetCurrentLength(len)
                .map_err(|e| err("设置录制缓冲长度失败", e))?;
            let sample = MFCreateSample().map_err(|e| err("创建录制样本失败", e))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| err("添加录制样本失败", e))?;
            sample
                .SetSampleTime(input.time)
                .map_err(|e| err("设置样本时间失败", e))?;
            sample
                .SetSampleDuration(input.duration)
                .map_err(|e| err("设置样本时长失败", e))?;
            self.0.WriteSample(input.stream, &sample).map_err(|error| {
                let retry = encoder_fault(error.code(), input.video);
                let reason = err(
                    if input.video {
                        "写入帧失败"
                    } else {
                        "写入音频失败"
                    },
                    error,
                );
                if retry {
                    Failure::Retry(reason)
                } else {
                    Failure::Stop(reason)
                }
            })
        }
    }

    fn stalled(&self, stream: u32, progress: &mut Progress) -> bool {
        use windows::Win32::Media::MediaFoundation::MF_SINK_WRITER_STATISTICS;
        let mut stats = MF_SINK_WRITER_STATISTICS {
            cb: std::mem::size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
            ..Default::default()
        };
        if unsafe { self.0.GetStatistics(stream, &mut stats) }.is_err() {
            return false;
        }
        let output = stats.qwNumSamplesEncoded.max(stats.qwNumSamplesProcessed);
        progress.stalled(output, stats.dwByteCountQueued, Instant::now())
    }

    fn finish(self) -> Result<(), String> {
        unsafe { self.0.Finalize().map_err(|e| err("收尾录制文件失败", e)) }
    }
}

fn unresponsive() -> Failure {
    Failure::Retry(
        crate::ui_text(
            "硬件编码器未响应",
            "The hardware encoder stopped responding.",
        )
        .into(),
    )
}

pub(super) type Closed = mpsc::Receiver<Result<(), String>>;

pub(super) enum Writer {
    Software(Sink),
    Hardware {
        input: Option<mpsc::SyncSender<Sample>>,
        reply: mpsc::Receiver<Result<(), Failure>>,
        closed: Closed,
    },
}

impl Writer {
    pub fn start(writer: IMFSinkWriter, hardware: bool) -> Result<Self, String> {
        let sink = Sink(writer);
        if !hardware {
            return Ok(Self::Software(sink));
        }
        let (input, samples) = mpsc::sync_channel::<Sample>(1);
        let (result, reply) = mpsc::sync_channel(1);
        let (done, closed) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || {
                let work = || {
                    let _thread = MediaThread::enter()?;
                    let mut progress = Progress::default();
                    let mut frames = 0u32;
                    for sample in samples {
                        if sample.video {
                            frames = frames.wrapping_add(1);
                        }
                        let outcome = if sample.video
                            && frames.is_multiple_of(FPS / 2)
                            && sink.stalled(sample.stream, &mut progress)
                        {
                            Err(unresponsive())
                        } else {
                            sink.write(sample)
                        };
                        let failed = outcome.is_err();
                        if result.send(outcome).is_err() || failed {
                            break;
                        }
                    }
                    sink.finish()
                };
                let _ = done.send(work());
            })
            .map_err(|error| error.to_string())?;
        Ok(Self::Hardware {
            input: Some(input),
            reply,
            closed,
        })
    }

    pub fn write(&mut self, sample: Sample) -> Result<(), Failure> {
        let (input, reply) = match self {
            Self::Software(sink) => return sink.write(sample),
            Self::Hardware { input, reply, .. } => (input, reply),
        };
        let Some(sender) = input else {
            return Err(Failure::Stop("录制编码器不可用".into()));
        };
        // FrameSink serializes all producers. A late reply must never
        // acknowledge another sample or race Finalize on the old writer.
        let result = sender
            .try_send(sample)
            .ok()
            .and_then(|()| reply.recv_timeout(Duration::from_secs(2)).ok())
            .unwrap_or_else(|| Err(unresponsive()));
        if result.is_err() {
            input.take();
        }
        result
    }

    pub fn close(self) -> Result<Option<Closed>, String> {
        match self {
            Self::Software(sink) => sink.finish().map(|()| None),
            Self::Hardware { closed, .. } => Ok(Some(closed)),
        }
    }
}

pub(super) fn wait(closed: Closed) -> Result<(), String> {
    closed
        .recv_timeout(Duration::from_secs(30))
        .map_err(|_| "等待硬件编码分段封装超时")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_must_stop_producing_output_while_frames_are_queued() {
        let mut progress = Progress::default();
        let tick = |second| Instant::now() + Duration::from_secs(second);
        assert!(!progress.stalled(10, 1024, tick(0)));
        assert!(!progress.stalled(11, 2048, tick(3)));
        assert!(!progress.stalled(11, 0, tick(6)));
        assert!(!progress.stalled(11, 2048, tick(7)));
        assert!(!progress.stalled(11, 2048, tick(8)));
        assert!(progress.stalled(11, 2048, tick(9)));
        assert!(!progress.stalled(12, 4096, tick(10)));
    }

    #[test]
    fn a_late_write_cannot_acknowledge_another_frame_or_race_finalization() {
        let (input, samples) = mpsc::sync_channel(1);
        let (result, reply) = mpsc::sync_channel(1);
        let (done, closed) = mpsc::sync_channel(1);
        let mut writer = Writer::Hardware {
            input: Some(input),
            reply,
            closed,
        };
        let bytes = Arc::new(vec![42u8; 4]);
        let frame = || Sample {
            stream: 0,
            video: true,
            bytes: bytes.clone(),
            time: 0,
            duration: 1,
        };
        assert!(matches!(writer.write(frame()), Err(Failure::Retry(_))));
        // The blocked worker still has exactly one immutable frame. Its late
        // success must not let the controller write to this file again.
        let pending = samples.try_recv().unwrap();
        assert!(Arc::ptr_eq(&pending.bytes, &bytes));
        assert!(matches!(
            samples.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert!(result.send(Ok(())).is_ok());
        assert!(matches!(writer.write(frame()), Err(Failure::Stop(_))));
        let closed = writer.close().unwrap().unwrap();
        done.send(Ok(())).unwrap();
        wait(closed).unwrap();
    }
}

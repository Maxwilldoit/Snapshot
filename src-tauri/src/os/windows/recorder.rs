//! Windows 窗口录制：Windows.Graphics.Capture 取帧 + Media Foundation 编码。
//!
//! 取代此前的 ffmpeg `gdigrab`。gdigrab 走 GDI `BitBlt`，抓的是屏幕上那块像素，
//! 抓不到 DWM 的合成层——硬件加速的窗口（Chrome、Electron、游戏）录出来是黑的；
//! 窗口被挡住就录到遮挡物；而且 ffmpeg 只认窗口标题，同名窗口会选错。
//!
//! WGC 直接从 DWM 拿合成后的帧，按 HWND 定位，这三件事都不存在。编码交给
//! Media Foundation。优先使用硬件 H.264，驱动失效时保留已录分片，沿用原采集会话续录。

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use windows::{
    core::{Interface, GUID, HRESULT, HSTRING, PCWSTR},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{E_INVALIDARG, HMODULE, HWND},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
                ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
            },
            Dxgi::{Common::DXGI_FORMAT, IDXGIDevice},
        },
        Media::Audio::{
            eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
            AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVE_FORMAT_PCM,
        },
        Media::MediaFoundation::{
            IMFAttributes, IMFByteStream, IMFMediaType, IMFSinkWriter, IMFSinkWriterEx,
            MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes, MFCreateDXGIDeviceManager,
            MFCreateFile, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
            MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFStartup,
            MFT_ENUM_HARDWARE_URL_Attribute, MFTranscodeContainerType_FMPEG4,
            MFTranscodeContainerType_MPEG4, MFVideoFormat_H264, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET, MFT_CATEGORY_VIDEO_ENCODER,
            MF_ACCESSMODE_WRITE, MF_E_ATTRIBUTENOTFOUND, MF_E_DXGI_DEVICE_NOT_INITIALIZED,
            MF_E_DXGI_NEW_VIDEO_DEVICE, MF_E_HW_MFT_FAILED_START_STREAMING, MF_FILEFLAGS_NONE,
            MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
            MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
            MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
            MF_OPENMODE_FAIL_IF_EXIST, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            MF_SINK_WRITER_D3D_MANAGER, MF_SINK_WRITER_DISABLE_THROTTLING,
            MF_TRANSCODE_CONTAINERTYPE, MF_VERSION,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
};

mod writer;
use writer::{Failure, Sample, Writer};

const FPS: u32 = 30;
/// MF 用一个 UINT64 表示「宽高」或「分子分母」：高 32 位在前，低 32 位在后。
/// MFSetAttributeSize / MFSetAttributeRatio 是 C++ 头文件里的内联函数，
/// Rust 绑定里没有，只能自己打包。
fn packed(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

/// 100 纳秒为单位，MF 的时间基准
const HNS_PER_SECOND: i64 = 10_000_000;

fn err(context: &str, error: windows::core::Error) -> String {
    format!("{context}：{}", error.message())
}

/// 码率按面积估，1080p 约 12Mbps。给高了浪费，给低了文字发糊。
fn bitrate_for(width: u32, height: u32) -> u32 {
    let pixels = u64::from(width) * u64::from(height);
    let scaled = pixels * 12_000_000 / (1920 * 1080);
    scaled.clamp(2_000_000, 40_000_000) as u32
}

// Each encoder, audio and finalization worker must enter the MTA before
// using Media Foundation, including the first call after a device failure.
struct MediaThread;

impl MediaThread {
    fn enter() -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| err("初始化媒体接口失败", e))?;
        Ok(Self)
    }
}

impl Drop for MediaThread {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

// mfreadwrite.h. This SDK attribute is not yet exposed by windows-rs.
const MF_READWRITE_USE_ONLY_HARDWARE_TRANSFORMS: GUID =
    GUID::from_u128(0xf9074427_bf8b_4f69_bbaf_524969056fb6);

#[derive(Clone, Copy)]
enum Acceleration<'a> {
    Hardware(&'a ID3D11Device),
    Automatic,
    Software,
}

impl Acceleration<'_> {
    fn configure(self, attributes: &IMFAttributes) -> windows::core::Result<()> {
        unsafe {
            attributes.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(!matches!(self, Self::Software)),
            )?;
            if let Self::Hardware(device) = self {
                // Hardware-only has no effect without a matching DXGI manager.
                // The encoder and WGC can now access this device concurrently.
                let protected: ID3D11Multithread = device.GetImmediateContext()?.cast()?;
                let _ = protected.SetMultithreadProtected(true);
                let mut token = 0;
                let mut manager = None;
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.ok_or_else(windows::core::Error::empty)?;
                manager.ResetDevice(device, token)?;
                attributes.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
                attributes.SetUINT32(&MF_READWRITE_USE_ONLY_HARDWARE_TRANSFORMS, 1)?;
            }
        }
        Ok(())
    }
}

// Check the H.264 transform, not a hardware color converter or the WGC
// adapter. Some machines expose an encoder only on their second GPU.
fn hardware_video(writer: &IMFSinkWriter, stream: u32) -> Option<bool> {
    let writer: IMFSinkWriterEx = writer.cast().ok()?;
    for index in 0.. {
        let mut kind = GUID::zeroed();
        let mut transform = None;
        unsafe {
            writer
                .GetTransformForStream(stream, index, Some(&mut kind), &mut transform)
                .ok()?;
            if kind == MFT_CATEGORY_VIDEO_ENCODER {
                let attributes = transform?.GetAttributes().ok()?;
                return match attributes.GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute) {
                    Ok(_) => Some(true),
                    Err(e) if e.code() == MF_E_ATTRIBUTENOTFOUND => Some(false),
                    Err(_) => None,
                };
            }
        }
    }
    None
}

fn encoder_fault(code: HRESULT, video: bool) -> bool {
    // Storage and Win32 I/O failures cannot be fixed by a different encoder.
    // Audio WriteSample can also report an asynchronous error from video.
    // Some drivers negotiate the media type successfully but reject the
    // first actual input buffer with E_INVALIDARG.
    if code == E_INVALIDARG {
        return video;
    }
    let facility = ((code.0 as u32) >> 16) & 0x1fff;
    if facility == 3 || facility == 7 {
        return false;
    }
    video
        || facility == 0x87a
        || matches!(
            code,
            MF_E_HW_MFT_FAILED_START_STREAMING
                | MF_E_DXGI_NEW_VIDEO_DEVICE
                | MF_E_DXGI_DEVICE_NOT_INITIALIZED
        )
}

fn video_type(width: u32, height: u32, subtype: GUID) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, packed(width, height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, packed(FPS, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed(1, 1))?;
        if subtype == MFVideoFormat_H264 {
            media.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_for(width, height))?;
        } else if subtype == MFVideoFormat_RGB32 {
            // Explicitly keep WGC's top-down rows. Hardware and software
            // color converters can otherwise assume opposite RGB32 strides.
            media.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
        }
        Ok(media)
    }
}

struct Encoder {
    writer: Writer,
    stream: u32,
    fallback: Option<PathBuf>,
    previous: Option<writer::Closed>,
    fragmented: bool,
    system_audio_stream: Option<u32>,
    microphone_stream: Option<u32>,
    width: u32,
    height: u32,
    /// 所有输入流共享一条相对时间轴，从首个音视频样本开始计时。
    base_time: Option<i64>,
    /// 实际写进去多少帧。一帧没有的话收尾会得到一个播放器打不开的空 MP4
    frames: u64,
}

impl Encoder {
    fn open(
        output: &Path,
        width: u32,
        height: u32,
        record_system_audio: bool,
        record_microphone: bool,
        device: Option<&ID3D11Device>,
    ) -> Result<Self, String> {
        let modes: &[Acceleration] = match device {
            Some(device) => &[
                Acceleration::Hardware(device),
                Acceleration::Automatic,
                Acceleration::Software,
            ],
            None => &[Acceleration::Software],
        };
        // Prefer a crash-recoverable container even when the hardware accepts
        // only ordinary MP4. Retry setup only before submitting any samples.
        let mut failure = String::new();
        for container in [
            MFTranscodeContainerType_FMPEG4,
            MFTranscodeContainerType_MPEG4,
        ] {
            for mode in modes {
                let file = unsafe {
                    MFCreateFile(
                        MF_ACCESSMODE_WRITE,
                        MF_OPENMODE_FAIL_IF_EXIST,
                        MF_FILEFLAGS_NONE,
                        &HSTRING::from(output.as_os_str()),
                    )
                    .map_err(|e| err("无法创建录制文件", e))?
                };
                match Self::new(
                    &file,
                    width,
                    height,
                    record_system_audio,
                    record_microphone,
                    container,
                    *mode,
                ) {
                    Ok(mut encoder) => {
                        if matches!(encoder.writer, Writer::Hardware { .. }) {
                            encoder.fallback = Some(crate::recording::software_output(output));
                        }
                        return Ok(encoder);
                    }
                    Err(error) => {
                        failure = error;
                        drop(file);
                        if let Err(io) = std::fs::remove_file(output) {
                            if io.kind() != std::io::ErrorKind::NotFound {
                                return Err(format!("{failure}\n{io}"));
                            }
                        }
                    }
                }
            }
        }
        Err(failure)
    }

    // A driver can block in SetInputMediaType or BeginWriting, before the
    // WriteSample watchdog exists. Hand over ownership before starting WGC.
    fn start(
        output: &Path,
        width: u32,
        height: u32,
        system_audio: bool,
        microphone: bool,
        device: &ID3D11Device,
    ) -> Result<Self, String> {
        let (ready, result) = mpsc::sync_channel(0);
        let primary = output.to_owned();
        let device = device.clone();
        let worker = std::thread::Builder::new().spawn(move || {
            let Ok(_thread) = MediaThread::enter() else {
                return;
            };
            let opened = Self::open(
                &primary,
                width,
                height,
                system_audio,
                microphone,
                Some(&device),
            );
            if let Err(mpsc::SendError(Ok(unused))) = ready.send(opened) {
                // The rendezvous timed out. This writer never saw a sample
                // and owns only the primary file, never the software take.
                let _ = unused.finish();
                let _ = std::fs::remove_file(primary);
            }
        });
        if worker.is_err() {
            return Self::open(output, width, height, system_audio, microphone, None);
        }
        if let Ok(opened) = result.recv_timeout(Duration::from_secs(2)) {
            return opened;
        }
        drop(result);
        Self::open(
            &crate::recording::software_output(output),
            width,
            height,
            system_audio,
            microphone,
            None,
        )
    }

    fn new(
        file: &IMFByteStream,
        width: u32,
        height: u32,
        record_system_audio: bool,
        record_microphone: bool,
        container: GUID,
        acceleration: Acceleration<'_>,
    ) -> Result<Self, String> {
        let attributes: IMFAttributes = unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 5).map_err(|e| err("创建编码器属性失败", e))?;
            attributes.ok_or_else(|| "创建编码器属性失败".to_string())?
        };
        unsafe {
            attributes
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &container)
                .map_err(|e| err("设置录制封装格式失败", e))?;
            acceleration
                .configure(&attributes)
                .map_err(|e| err("配置视频编码器失败", e))?;
            // 采集帧是实时来的，不需要 sink 再限速
            attributes
                .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
                .map_err(|e| err("配置编码器失败", e))?;
        }

        let writer = unsafe {
            MFCreateSinkWriterFromURL(PCWSTR::null(), file, &attributes)
                .map_err(|e| err("无法创建录制文件", e))?
        };

        let out_type = video_type(width, height, MFVideoFormat_H264)
            .map_err(|e| err("配置 H.264 输出格式失败", e))?;
        let stream = unsafe {
            writer
                .AddStream(&out_type)
                .map_err(|e| err("添加视频轨失败", e))?
        };

        // WGC gives us BGRA8, which matches Media Foundation RGB32.
        let in_type = video_type(width, height, MFVideoFormat_RGB32)
            .map_err(|e| err("配置视频输入格式失败", e))?;
        unsafe {
            writer
                .SetInputMediaType(stream, &in_type, None)
                .map_err(|e| err("设置输入格式失败", e))?;
        }

        let system_audio_stream = if record_system_audio {
            Some(add_audio_stream(&writer)?)
        } else {
            None
        };
        let microphone_stream = if record_microphone {
            Some(add_audio_stream(&writer)?)
        } else {
            None
        };
        unsafe {
            writer.BeginWriting().map_err(|e| err("开始录制失败", e))?;
        }

        let hardware = match acceleration {
            Acceleration::Hardware(_) => true,
            Acceleration::Automatic => hardware_video(&writer, stream).unwrap_or(true),
            Acceleration::Software => false,
        };
        Ok(Self {
            writer: Writer::start(writer, hardware)?,
            stream,
            system_audio_stream,
            microphone_stream,
            width,
            height,
            fallback: None,
            previous: None,
            fragmented: container == MFTranscodeContainerType_FMPEG4,
            base_time: None,
            frames: 0,
        })
    }

    /// `frame` 已按 MF 的行序排好（见 pack_frame），直接整块拷进样本。
    fn write(&mut self, frame: &Arc<Vec<u8>>, timestamp: i64) -> Result<(), String> {
        let total = self.width as usize * 4 * self.height as usize;
        if frame.len() != total {
            return Err("帧数据不完整".into());
        }

        self.submit(None, frame, timestamp, HNS_PER_SECOND / i64::from(FPS))?;
        self.frames += 1;
        Ok(())
    }

    // WriteSample can surface an asynchronous GPU error on either stream.
    // Construct the retry sample with the new stream index and time origin.
    fn submit(
        &mut self,
        audio: Option<AudioSource>,
        bytes: &Arc<Vec<u8>>,
        timestamp: i64,
        duration: i64,
    ) -> Result<(), String> {
        if bytes.is_empty() || duration <= 0 {
            return Ok(());
        }
        loop {
            let stream = match audio {
                Some(AudioSource::System) => self.system_audio_stream,
                Some(AudioSource::Microphone) => self.microphone_stream,
                None => Some(self.stream),
            }
            .ok_or("录制轨道不可用")?;
            let base = *self.base_time.get_or_insert(timestamp);
            let reason = match self.writer.write(Sample {
                stream,
                video: audio.is_none(),
                bytes: Arc::clone(bytes),
                time: (timestamp - base).max(0),
                duration,
            }) {
                Ok(()) => return Ok(()),
                Err(Failure::Retry(reason)) if self.fallback.is_some() => reason,
                Err(Failure::Stop(reason) | Failure::Retry(reason)) => return Err(reason),
            };
            self.switch_to_software()
                .map_err(|e| format!("{reason}\n{e}"))?;
        }
    }

    fn switch_to_software(&mut self) -> Result<(), String> {
        let output = self.fallback.take().ok_or("软件编码不可用")?;
        let replacement = Self::open(
            &output,
            self.width,
            self.height,
            self.system_audio_stream.is_some(),
            self.microphone_stream.is_some(),
            None,
        )?;
        let prior = std::mem::replace(self, replacement);
        // Finalize can wait for the driver. Do not hold up WGC or WASAPI
        // while the old file drains. stop() will wait for both files.
        self.previous = prior.writer.close()?;
        Ok(())
    }

    fn finish(self) -> Result<(), String> {
        let result = self
            .writer
            .close()
            .and_then(|pending| pending.map_or(Ok(()), writer::wait));
        if let Some(previous) = self.previous {
            writer::wait(previous)?;
        }
        result
    }
}

const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u32 = 2;
const AUDIO_BYTES_PER_SAMPLE: u32 = 2;
const AUDIO_BLOCK_ALIGN: u32 = AUDIO_CHANNELS * AUDIO_BYTES_PER_SAMPLE;
const CLSID_MMDEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);

#[derive(Clone, Copy)]
enum AudioSource {
    System,
    Microphone,
}

fn add_audio_stream(writer: &IMFSinkWriter) -> Result<u32, String> {
    let output_type =
        unsafe { MFCreateMediaType().map_err(|e| err("创建 AAC 音频格式失败", e))? };
    unsafe {
        output_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| err("设置 AAC 音频类型失败", e))?;
        output_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
            .map_err(|e| err("设置 AAC 编码失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(|e| err("配置 AAC 位深失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
            .map_err(|e| err("配置 AAC 采样率失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)
            .map_err(|e| err("配置 AAC 声道失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)
            .map_err(|e| err("配置 AAC 码率失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)
            .map_err(|e| err("配置 AAC profile 失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)
            .map_err(|e| err("配置 AAC payload 失败", e))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)
            .map_err(|e| err("配置 AAC 对齐失败", e))?;
    }
    let stream = unsafe {
        writer
            .AddStream(&output_type)
            .map_err(|e| err("添加 AAC 音轨失败", e))?
    };

    let input_type =
        unsafe { MFCreateMediaType().map_err(|e| err("创建 PCM 音频格式失败", e))? };
    unsafe {
        input_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| err("设置 PCM 音频类型失败", e))?;
        input_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
            .map_err(|e| err("设置 PCM 编码失败", e))?;
        input_type
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(|e| err("配置 PCM 位深失败", e))?;
        input_type
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
            .map_err(|e| err("配置 PCM 采样率失败", e))?;
        input_type
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)
            .map_err(|e| err("配置 PCM 声道失败", e))?;
        input_type
            .SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                AUDIO_SAMPLE_RATE * AUDIO_BLOCK_ALIGN,
            )
            .map_err(|e| err("配置 PCM 字节率失败", e))?;
        input_type
            .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, AUDIO_BLOCK_ALIGN)
            .map_err(|e| err("配置 PCM 块对齐失败", e))?;
        writer
            .SetInputMediaType(stream, &input_type, None)
            .map_err(|e| err("设置 PCM 音频输入失败", e))?;
    }
    Ok(stream)
}

fn start_audio_worker(
    source: AudioSource,
    sink: Arc<Mutex<Option<FrameSink>>>,
    stopped: Arc<AtomicBool>,
    recording_epoch: Instant,
) -> Result<std::thread::JoinHandle<Result<(), String>>, String> {
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        let _thread = match MediaThread::enter() {
            Ok(thread) => thread,
            Err(message) => {
                let _ = ready_tx.send(Err(message.clone()));
                return Err(message);
            }
        };
        capture_audio_loop(source, sink, stopped, recording_epoch, ready_tx)
    });

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(worker),
        Ok(Err(error)) => {
            let _ = worker.join();
            Err(error)
        }
        Err(_) => {
            let _ = worker.join();
            Err("音频采集线程意外退出".into())
        }
    }
}

fn capture_audio_loop(
    source: AudioSource,
    sink: Arc<Mutex<Option<FrameSink>>>,
    stopped: Arc<AtomicBool>,
    recording_epoch: Instant,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) -> Result<(), String> {
    let initialized: Result<(IAudioClient, IAudioCaptureClient, &'static str), String> = (|| unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&CLSID_MMDEVICE_ENUMERATOR, None, CLSCTX_ALL)
                .map_err(|e| err("找不到 Windows 音频设备", e))?;
        let (flow, label) = match source {
            AudioSource::System => (eRender, "系统音频"),
            AudioSource::Microphone => (eCapture, "麦克风"),
        };
        let device = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .map_err(|e| {
                err(
                    &format!("无法获取默认{label}设备，请检查系统音频设置和麦克风隐私权限"),
                    e,
                )
            })?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| err(&format!("无法打开{label}设备"), e))?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: AUDIO_CHANNELS as u16,
            nSamplesPerSec: AUDIO_SAMPLE_RATE,
            nAvgBytesPerSec: AUDIO_SAMPLE_RATE * AUDIO_BLOCK_ALIGN,
            nBlockAlign: AUDIO_BLOCK_ALIGN as u16,
            wBitsPerSample: (AUDIO_BYTES_PER_SAMPLE * 8) as u16,
            cbSize: 0,
        };
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if matches!(source, AudioSource::System) {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &format, None)
            .map_err(|e| err(&format!("启动{label}采集失败"), e))?;
        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| err(&format!("连接{label}数据流失败"), e))?;
        client
            .Start()
            .map_err(|e| err(&format!("启动{label}采集失败"), e))?;
        Ok((client, capture, label))
    })();

    let (client, capture, label) = match initialized {
        Ok(value) => value,
        Err(error) => {
            let _ = ready_tx.send(Err(error.clone()));
            return Err(error);
        }
    };
    let _ = ready_tx.send(Ok(()));

    let result = (|| {
        while !stopped.load(Ordering::SeqCst) {
            let packet_frames = unsafe {
                capture
                    .GetNextPacketSize()
                    .map_err(|e| err(&format!("读取{label}数据失败"), e))?
            };
            if packet_frames == 0 {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }

            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            unsafe {
                capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .map_err(|e| err(&format!("读取{label}数据失败"), e))?;
            }
            let byte_count = frames as usize * AUDIO_BLOCK_ALIGN as usize;
            let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                vec![0; byte_count]
            } else if data.is_null() || byte_count == 0 {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(data, byte_count) }.to_vec()
            };
            unsafe { capture.ReleaseBuffer(frames) }
                .map_err(|e| err(&format!("释放{label}缓冲区失败"), e))?;

            let duration = (i64::from(frames) * HNS_PER_SECOND) / i64::from(AUDIO_SAMPLE_RATE);
            let elapsed = recording_epoch.elapsed().as_nanos() / 100;
            let timestamp = (elapsed.min(i64::MAX as u128) as i64)
                .saturating_sub(duration)
                .max(0);
            let mut guard = sink.lock();
            let Some(frame_sink) = guard.as_mut() else {
                break;
            };
            frame_sink
                .encoder
                .submit(Some(source), &Arc::new(samples), timestamp, duration)?;
        }
        Ok(())
    })();
    let _ = unsafe { client.Stop() };
    result
}

/// 保留 D3D 自顶向下的行序，去掉每行末尾的补齐字节。
fn pack_frame(pixels: &[u8], stride: usize, width: u32, height: u32) -> Vec<u8> {
    let row_bytes = width as usize * 4;
    let mut packed = vec![0u8; row_bytes * height as usize];
    for row in 0..height as usize {
        let src = row * stride;
        let dst = row * row_bytes;
        if src + row_bytes > pixels.len() {
            break;
        }
        packed[dst..dst + row_bytes].copy_from_slice(&pixels[src..src + row_bytes]);
    }
    packed
}

/// 窗口在录制中改变尺寸时，WGC 会继续提供新尺寸的纹理。编码器不能在中途改变
/// H.264 流尺寸，因此在进入编码器前把每一帧映射回开始时约定的输出尺寸。
fn pack_frame_scaled(
    pixels: &[u8],
    stride: usize,
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
) -> Vec<u8> {
    if source_width == width && source_height == height {
        return pack_frame(pixels, stride, width, height);
    }
    let row_bytes = width as usize * 4;
    let mut packed = vec![0u8; row_bytes * height as usize];
    for row in 0..height as usize {
        let source_y = ((row as u64 * u64::from(source_height)) / u64::from(height))
            .min(u64::from(source_height.saturating_sub(1))) as usize;
        let source = source_y.saturating_mul(stride);
        for column in 0..width as usize {
            let source_x = ((column as u64 * u64::from(source_width)) / u64::from(width))
                .min(u64::from(source_width.saturating_sub(1))) as usize;
            let from = source.saturating_add(source_x * 4);
            let to = row * row_bytes + column * 4;
            if from + 4 > pixels.len() {
                break;
            }
            packed[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
        }
    }
    packed
}

const MAX_CAPTURE_DIMENSION: i32 = 16_384;

fn normalize_pool_size(size: SizeInt32) -> SizeInt32 {
    SizeInt32 {
        Width: size.Width.clamp(1, MAX_CAPTURE_DIMENSION),
        Height: size.Height.clamp(1, MAX_CAPTURE_DIMENSION),
    }
}

/// 仅在目标内容尺寸有效且与当前帧池尺寸不同时返回需要重建的新尺寸。
/// 最小化或过渡态可能报出 0×0，此时保持现有帧池不动，避免 `Recreate` 报参数无效。
fn next_pool_size(current: SizeInt32, content: SizeInt32) -> Option<SizeInt32> {
    if content.Width <= 0 || content.Height <= 0 {
        return None;
    }
    let target = normalize_pool_size(content);
    if target.Width == current.Width && target.Height == current.Height {
        None
    } else {
        Some(target)
    }
}

/// 窗口缩小时，重建帧池前的过渡帧仍在旧的大纹理左上角绘制有效内容；
/// 取 `content_size` 与纹理实际尺寸的较小值，避免把右下方的黑色填充一起缩放进画面。
fn effective_source_dims(
    texture_width: u32,
    texture_height: u32,
    content: SizeInt32,
) -> (u32, u32) {
    if content.Width > 0 && content.Height > 0 {
        (
            (content.Width as u32).min(texture_width).max(1),
            (content.Height as u32).min(texture_height).max(1),
        )
    } else {
        (texture_width.max(1), texture_height.max(1))
    }
}

struct StagingTexture {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    texture: ID3D11Texture2D,
}

fn ensure_staging_texture(
    device: &ID3D11Device,
    cache: &mut Option<StagingTexture>,
    desc: &D3D11_TEXTURE2D_DESC,
) -> Option<ID3D11Texture2D> {
    if let Some(existing) = cache.as_ref() {
        if existing.width == desc.Width
            && existing.height == desc.Height
            && existing.format == desc.Format
        {
            return Some(existing.texture.clone());
        }
    }
    let mut staging_desc = *desc;
    staging_desc.Usage = D3D11_USAGE_STAGING;
    staging_desc.BindFlags = 0;
    staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    staging_desc.MiscFlags = 0;
    let mut created: Option<ID3D11Texture2D> = None;
    if unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut created)) }.is_err() {
        return None;
    }
    let created = created?;
    *cache = Some(StagingTexture {
        width: desc.Width,
        height: desc.Height,
        format: desc.Format,
        texture: created.clone(),
    });
    Some(created)
}

struct FrameSink {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// 窗口尺寸或 DPI 变化时重建 WGC 帧池复用同一 WinRT Direct3D 设备。
    winrt_device: IDirect3DDevice,
    /// 当前 WGC 帧池尺寸，用于对比 `frame.ContentSize()` 避免无变化时重复重建。
    pool_size: SizeInt32,
    encoder: Encoder,
    /// 复用同尺寸/格式的 CPU staging 纹理，避免在 60–144Hz 帧回调中每帧创建并销毁 GPU 资源。
    staging: Option<StagingTexture>,
    /// 最近一帧。窗口静止不重绘时 FrameArrived 根本不触发，
    /// 定时器就靠它补帧，保证时间轴连续、文件可播。
    latest: Option<Arc<Vec<u8>>>,
}

// WGC and the timer serialize access to the D3D context and the software
// writer under the same mutex. The hardware writer owns its own MTA thread.
unsafe impl Send for FrameSink {}

/// 录制中的句柄。停止时交还产物路径。
pub struct ActiveRecording {
    session: GraphicsCaptureSession,
    frame_pool: Direct3D11CaptureFramePool,
    sink: Arc<Mutex<Option<FrameSink>>>,
    stopped: Arc<AtomicBool>,
    /// 按固定帧率补帧的线程，停止时要先收掉它再 Finalize
    pacer: std::thread::JoinHandle<Result<(), String>>,
    closed: Arc<AtomicBool>,
    pub(super) fragmented: bool,
    audio_workers: Vec<std::thread::JoinHandle<Result<(), String>>>,
    output: PathBuf,
}

impl ActiveRecording {
    pub fn exit_reason(&self) -> Option<String> {
        if self.closed.load(Ordering::Acquire) {
            Some("被录制的窗口已关闭".into())
        } else if self.pacer.is_finished() {
            Some("视频写入线程意外结束".into())
        } else if self.audio_workers.iter().any(|worker| worker.is_finished()) {
            Some("音频采集线程意外结束".into())
        } else {
            None
        }
    }

    /// Stop all producers even on error. The MP4 trailer can still be written.
    pub fn stop(self) -> Result<(PathBuf, u64), String> {
        self.stopped.store(true, Ordering::SeqCst);
        // Normal stop and the watchdog run on different workers. Quit can
        // also call us on the WebView's STA, which must keep its apartment.
        let media_thread = MediaThread::enter();
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
        let mut failure = self
            .pacer
            .join()
            .unwrap_or_else(|_| Err("视频写入线程异常退出".into()))
            .err();
        for worker in self.audio_workers {
            if let Err(error) = worker
                .join()
                .unwrap_or_else(|_| Err("音频采集线程异常退出".into()))
            {
                failure.get_or_insert(error);
            }
        }
        let sink = self.sink.lock().take().ok_or("录制编码器不可用")?;
        let frames = sink.encoder.frames;
        if media_thread.is_ok() {
            sink.encoder.finish()?;
        } else {
            // The capture objects are agile. Finish the MTA-owned encoder
            // on a fresh worker before returning control to the quit path.
            std::thread::Builder::new()
                .spawn(move || {
                    let _thread = MediaThread::enter()?;
                    sink.encoder.finish()
                })
                .map_err(|error| error.to_string())?
                .join()
                .map_err(|_| "视频写入线程异常退出")??;
        }
        if let Some(error) = failure {
            return Err(error);
        }
        if frames == 0 {
            return Err("录制没有收到任何视频帧，未生成文件".into());
        }
        Ok((self.output, frames))
    }
}

fn create_d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    // WGC 的帧池要求设备支持 BGRA
    for (driver, flags) in [
        (
            D3D_DRIVER_TYPE_HARDWARE,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
        ),
        (D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
        (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT),
    ] {
        let mut device = None;
        let mut context = None;
        let result = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if result.is_ok() {
            if let (Some(device), Some(context)) = (device, context) {
                return Ok((device, context));
            }
        }
    }
    Err("无法创建 Direct3D 设备".into())
}

/// 窗口是否处于最小化。
///
/// 最小化后 DWM 不再为它合成画面，WGC 一帧也拿不到——实测正常状态 44 帧、
/// 最小化 0 帧。所以必须在开录前拦下来，否则只会写出一个空文件。
pub fn is_minimized(hwnd: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
    unsafe { IsIconic(hwnd as usize as *mut core::ffi::c_void) != 0 }
}

/// The capability report and actual entry point must agree on OS support.
pub(crate) fn probe() -> Result<(), String> {
    if GraphicsCaptureSession::IsSupported().unwrap_or(false) {
        Ok(())
    } else {
        Err("当前系统不支持窗口录制（需要 Windows 10 1903 或更高）".into())
    }
}

fn start_media_foundation() -> Result<(), String> {
    // A failed initialization must be retryable on the next recording.
    static STARTED: Mutex<bool> = Mutex::new(false);
    let mut started = STARTED.lock();
    if !*started {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }
            .map_err(|e| err("初始化编码器失败", e))?;
        *started = true;
    }
    Ok(())
}

/// 开始录制 `hwnd` 指向的窗口。
pub fn start(
    hwnd: isize,
    include_cursor: bool,
    record_system_audio: bool,
    record_microphone: bool,
    output: &Path,
) -> Result<ActiveRecording, String> {
    let _thread = MediaThread::enter()?;
    probe()?;
    start_media_foundation()?;

    let item: GraphicsCaptureItem = unsafe {
        let interop: IGraphicsCaptureItemInterop =
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .map_err(|e| err("无法访问窗口采集接口", e))?;
        interop
            .CreateForWindow(HWND(hwnd as *mut _))
            .map_err(|e| err("无法采集该窗口", e))?
    };

    let size: SizeInt32 = item.Size().map_err(|e| err("读取窗口尺寸失败", e))?;
    // H.264 要求宽高为偶数，奇数会被编码器拒绝
    let width = (size.Width.max(2) as u32) & !1;
    let height = (size.Height.max(2) as u32) & !1;

    let (device, context) = create_d3d_device()?;
    let dxgi: IDXGIDevice = device.cast().map_err(|e| err("获取 DXGI 设备失败", e))?;
    let d3d_device: IDirect3DDevice = unsafe {
        let inspectable =
            CreateDirect3D11DeviceFromDXGIDevice(&dxgi).map_err(|e| err("创建采集设备失败", e))?;
        inspectable.cast().map_err(|e| err("创建采集设备失败", e))?
    };

    let pool_size = normalize_pool_size(size);
    let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &d3d_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        pool_size,
    )
    .map_err(|e| err("创建帧池失败", e))?;

    let session = frame_pool
        .CreateCaptureSession(&item)
        .map_err(|e| err("创建采集会话失败", e))?;
    // 光标是否入画跟随设置，与其它平台一致
    let _ = session.SetIsCursorCaptureEnabled(include_cursor);
    // Win11 起可以去掉采集时那圈黄框；老系统上这个属性不存在，忽略失败即可
    let _ = session.SetIsBorderRequired(false);

    let closed = Arc::new(AtomicBool::new(false));
    let closed_event = Arc::clone(&closed);
    item.Closed(&TypedEventHandler::new(move |_, _| {
        closed_event.store(true, Ordering::Release);
        Ok(())
    }))
    .map_err(|e| err("监听录制窗口关闭失败", e))?;

    let encoder = Encoder::start(
        output,
        width,
        height,
        record_system_audio,
        record_microphone,
        &device,
    )?;
    let fragmented = encoder.fragmented;
    let sink = Arc::new(Mutex::new(Some(FrameSink {
        device,
        context,
        winrt_device: d3d_device,
        pool_size,
        encoder,
        staging: None,
        latest: None,
    })));
    let stopped = Arc::new(AtomicBool::new(false));

    let failed_copies = Arc::new(AtomicU32::new(0));
    let handler_failed = Arc::clone(&failed_copies);
    let handler_sink = Arc::clone(&sink);
    let handler_stopped = Arc::clone(&stopped);
    frame_pool
        .FrameArrived(&TypedEventHandler::new(
            move |pool: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
                if handler_stopped.load(Ordering::SeqCst) {
                    return Ok(());
                }
                let Some(pool) = pool.as_ref() else {
                    return Ok(());
                };
                let Ok(frame) = pool.TryGetNextFrame() else {
                    return Ok(());
                };
                // Count only delivered frames. No callbacks on a static window
                // or a minimized window are normal and must never time out.
                handler_failed.fetch_add(1, Ordering::Relaxed);
                let content_size = frame.ContentSize().unwrap_or(SizeInt32 {
                    Width: 0,
                    Height: 0,
                });

                let recreate = {
                    let Ok(surface) = frame.Surface() else {
                        let _ = frame.Close();
                        return Ok(());
                    };
                    let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() else {
                        let _ = frame.Close();
                        return Ok(());
                    };
                    let texture: ID3D11Texture2D = match unsafe { access.GetInterface() } {
                        Ok(texture) => texture,
                        Err(_) => {
                            let _ = frame.Close();
                            return Ok(());
                        }
                    };

                    let mut guard = handler_sink.lock();
                    let Some(sink) = guard.as_mut() else {
                        let _ = frame.Close();
                        return Ok(());
                    };

                    // 采集纹理在 GPU 上且不可 CPU 读，先拷进一张复用的 staging 纹理再映射
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe { texture.GetDesc(&mut desc) };
                    if desc.Width > 0 && desc.Height > 0 {
                        if let Some(staging) =
                            ensure_staging_texture(&sink.device, &mut sink.staging, &desc)
                        {
                            unsafe { sink.context.CopyResource(&staging, &texture) };

                            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                            if unsafe {
                                sink.context
                                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                            }
                            .is_ok()
                            {
                                let stride = mapped.RowPitch as usize;
                                let pixels = unsafe {
                                    std::slice::from_raw_parts(
                                        mapped.pData as *const u8,
                                        stride * desc.Height as usize,
                                    )
                                };
                                let (source_width, source_height) =
                                    effective_source_dims(desc.Width, desc.Height, content_size);
                                // 只更新「最近一帧」，写入交给定时器——采集是事件驱动的，
                                // 直接在这里写会让输出帧率随窗口重绘频率漂移
                                let (width, height) = (sink.encoder.width, sink.encoder.height);
                                sink.latest = Some(Arc::new(pack_frame_scaled(
                                    pixels,
                                    stride,
                                    source_width,
                                    source_height,
                                    width,
                                    height,
                                )));
                                unsafe { sink.context.Unmap(&staging, 0) };
                                handler_failed.store(0, Ordering::Relaxed);
                            }
                        }
                    }

                    next_pool_size(sink.pool_size, content_size)
                        .map(|target| (sink.winrt_device.clone(), target))
                };

                // 先释放旧帧与纹理引用并解除互斥锁，再按新内容尺寸重建帧池，
                // 保证窗口放大或跨 DPI 拖屏后采集纹理随之更新且不死锁。
                let _ = frame.Close();
                drop(frame);

                if let Some((winrt_device, target)) = recreate {
                    if !handler_stopped.load(Ordering::SeqCst)
                        && pool
                            .Recreate(
                                &winrt_device,
                                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                                2,
                                target,
                            )
                            .is_ok()
                    {
                        if let Some(sink) = handler_sink.lock().as_mut() {
                            sink.pool_size = target;
                        }
                    }
                }
                Ok(())
            },
        ))
        .map_err(|e| err("注册帧回调失败", e))?;

    let recording_epoch = Instant::now();
    session.StartCapture().map_err(|e| err("启动录制失败", e))?;

    let mut audio_workers = Vec::new();
    for source in [
        record_system_audio.then_some(AudioSource::System),
        record_microphone.then_some(AudioSource::Microphone),
    ]
    .into_iter()
    .flatten()
    {
        match start_audio_worker(
            source,
            Arc::clone(&sink),
            Arc::clone(&stopped),
            recording_epoch,
        ) {
            Ok(worker) => audio_workers.push(worker),
            Err(error) => {
                stopped.store(true, Ordering::SeqCst);
                let _ = session.Close();
                let _ = frame_pool.Close();
                for worker in audio_workers {
                    let _ = worker.join();
                }
                if let Some(sink) = sink.lock().take() {
                    let _ = sink.encoder.finish();
                }
                return Err(error);
            }
        }
    }

    // 按固定节奏往编码器里灌帧。窗口不重绘时 FrameArrived 不触发，
    // 没有这个定时器就会写出一个零帧、播放器打不开的空 MP4——
    // 这正是「把别的应用压在上面再录」会坏掉的原因。
    let pacer_sink = Arc::clone(&sink);
    let pacer_stopped = Arc::clone(&stopped);
    let pacer = std::thread::spawn(move || -> Result<(), String> {
        // This worker may have to create a new Sink Writer after startup.
        let _thread = MediaThread::enter()?;
        let interval = std::time::Duration::from_nanos(1_000_000_000 / u64::from(FPS));
        let mut tick = 0u64;
        while !pacer_stopped.load(Ordering::SeqCst) {
            tick += 1;
            let due = interval * tick as u32;
            let now = recording_epoch.elapsed();
            if due > now {
                std::thread::sleep(due - now);
            }
            if pacer_stopped.load(Ordering::SeqCst) {
                break;
            }
            if failed_copies.load(Ordering::Relaxed) >= 60 {
                return Err("无法读取连续送达的窗口画面，已停止录制".into());
            }
            let mut guard = pacer_sink.lock();
            let Some(sink) = guard.as_mut() else { break };
            if tick.is_multiple_of(u64::from(FPS)) {
                unsafe { sink.device.GetDeviceRemovedReason() }
                    .map_err(|e| err("录制显卡设备不可用", e))?;
            }
            // 分开借用：latest 只读，encoder 要可变
            let FrameSink {
                encoder, latest, ..
            } = sink;
            if let Some(frame) = latest.as_ref() {
                let timestamp =
                    (recording_epoch.elapsed().as_nanos() / 100).min(i64::MAX as u128) as i64;
                encoder.write(frame, timestamp)?;
                // A timed-out driver can leave the pacer dozens of ticks behind.
                // Keep the capture clock and resume at the next real tick.
                if encoder.previous.is_some() {
                    tick = tick
                        .max((recording_epoch.elapsed().as_nanos() / interval.as_nanos()) as u64);
                }
            } else if recording_epoch.elapsed() >= Duration::from_secs(10) {
                return Err("启动后 10 秒内没有收到视频帧".into());
            }
        }
        Ok(())
    });

    Ok(ActiveRecording {
        session,
        frame_pool,
        sink,
        stopped,
        pacer,
        closed,
        fragmented,
        audio_workers,
        output: output.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_errors_can_surface_on_audio_but_storage_errors_never_switch() {
        use windows::Win32::{
            Foundation::{ERROR_DISK_FULL, E_ACCESSDENIED, STG_E_MEDIUMFULL},
            Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED,
        };
        for video in [true, false] {
            for failure in [
                MF_E_HW_MFT_FAILED_START_STREAMING,
                MF_E_DXGI_NEW_VIDEO_DEVICE,
                MF_E_DXGI_DEVICE_NOT_INITIALIZED,
                DXGI_ERROR_DEVICE_REMOVED,
            ] {
                assert!(encoder_fault(failure, video));
            }
            for failure in [
                STG_E_MEDIUMFULL,
                ERROR_DISK_FULL.to_hresult(),
                E_ACCESSDENIED,
            ] {
                assert!(!encoder_fault(failure, video));
            }
            assert_eq!(encoder_fault(E_INVALIDARG, video), video);
        }
    }

    // Runs entirely on synthetic BGRA. No user window, microphone or screen
    // sharing permissions are needed. Requires the Windows media codecs.
    #[test]
    #[ignore = "requires Windows Media Foundation H.264 encode and decode"]
    fn software_handoff_preserves_both_movies() -> Result<(), String> {
        let _thread = MediaThread::enter()?;
        start_media_foundation()?;
        let stage = std::env::temp_dir().join(format!("snapshot-switch-{}", std::process::id()));
        std::fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let output = stage.join("recording.mp4");
        let next = crate::recording::software_output(&output);
        let (device, _) = create_d3d_device()?;
        let mut encoder = Encoder::open(&output, 640, 360, false, false, Some(&device))?;
        // Also exercise the handoff on Windows runners without a physical GPU.
        encoder.fallback = Some(next.clone());
        // Opposite top and bottom halves catch a vertical flip on either
        // side of the handoff. Exercise both packing paths.
        let frame = |width: u32, top: u8| {
            let stride = width as usize * 4;
            let mut pixels = vec![top; stride * 360];
            pixels[stride * 180..].fill(255 - top);
            Arc::new(pack_frame_scaled(&pixels, stride, width, 360, 640, 360))
        };
        let dark = frame(640, 0);
        let light = frame(320, 255);
        for index in 0..60 {
            if index == 30 {
                encoder.switch_to_software()?;
                assert!(encoder.fallback.is_none() && encoder.base_time.is_none());
            }
            encoder.write(
                if index < 30 { &dark } else { &light },
                index * HNS_PER_SECOND / 30,
            )?;
        }
        encoder.finish()?;
        for (path, bright) in [(output, false), (next, true)] {
            let (w, h, bytes) = decode_first_frame(&path)?;
            assert_eq!((w, h), (640, 360));
            let top = bytes[90 * 640 * 4];
            let bottom = bytes[270 * 640 * 4];
            let (dark, light) = if bright { (bottom, top) } else { (top, bottom) };
            assert!(
                dark < 20 && light > 235,
                "{path:?}: top={top}, bottom={bottom}"
            );
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        std::fs::remove_dir(stage).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn rgb32_keeps_top_down_rows_and_removes_padding_with_or_without_scaling() {
        let red = [0, 0, 255, 255];
        let blue = [255, 0, 0, 255];
        let padding = [42; 4];
        let source = [red, red, padding, blue, blue, padding].concat();
        let packed = pack_frame_scaled(&source, 12, 2, 2, 2, 2);
        assert_eq!(packed, [red, red, blue, blue].concat());
        let scaled = pack_frame_scaled(&source, 12, 2, 2, 4, 4);
        assert_eq!(scaled, [red.repeat(8), blue.repeat(8)].concat());
    }

    #[test]
    fn pool_size_recreates_only_on_valid_dimension_change() {
        let initial = normalize_pool_size(SizeInt32 {
            Width: 1055,
            Height: 787,
        });
        assert_eq!((initial.Width, initial.Height), (1055, 787));

        // 相同奇数尺寸不触发重建，避免每帧死循环 Recreate
        assert!(next_pool_size(
            initial,
            SizeInt32 {
                Width: 1055,
                Height: 787
            }
        )
        .is_none());
        // 最小化或过渡态 0/负数尺寸忽略
        assert!(next_pool_size(
            initial,
            SizeInt32 {
                Width: 0,
                Height: 0
            }
        )
        .is_none());
        assert!(next_pool_size(
            initial,
            SizeInt32 {
                Width: -1,
                Height: 600
            }
        )
        .is_none());
        // 窗口放大/跨 DPI 缩放触发重建
        let grown = next_pool_size(
            initial,
            SizeInt32 {
                Width: 1920,
                Height: 1080,
            },
        )
        .unwrap();
        assert_eq!((grown.Width, grown.Height), (1920, 1080));
        // 超出 D3D11 上限时钳制到 16384
        let clamped = next_pool_size(
            initial,
            SizeInt32 {
                Width: 20_000,
                Height: 1000,
            },
        )
        .unwrap();
        assert_eq!(
            (clamped.Width, clamped.Height),
            (MAX_CAPTURE_DIMENSION, 1000)
        );
    }

    #[test]
    fn effective_source_dims_crops_shrunk_content_and_clamps_grown_content() {
        // 窗口从 4×4 缩成 2×2 的过渡帧：仅左上角 2×2 有内容，右侧和底部是黑边
        let (sw, sh) = effective_source_dims(
            4,
            4,
            SizeInt32 {
                Width: 2,
                Height: 2,
            },
        );
        assert_eq!((sw, sh), (2, 2));

        let green = [0, 255, 0, 255];
        let black = [0, 0, 0, 255];
        let mut padded = Vec::new();
        padded.extend_from_slice(&[green, green, black, black].concat());
        padded.extend_from_slice(&[green, green, black, black].concat());
        padded.extend_from_slice(&[black, black, black, black].concat());
        padded.extend_from_slice(&[black, black, black, black].concat());
        let packed = pack_frame_scaled(&padded, 16, sw, sh, 4, 4);
        assert!(packed.as_chunks::<4>().0.iter().all(|px| *px == green));

        // 窗口放大超出旧纹理时钳制到旧纹理实际宽高，避免越界读
        assert_eq!(
            effective_source_dims(
                640,
                480,
                SizeInt32 {
                    Width: 1280,
                    Height: 960
                }
            ),
            (640, 480)
        );
    }

    #[test]
    fn staging_texture_reuses_same_size_and_recreates_on_resize() {
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
        };
        let (device, _context) = create_d3d_device().expect("应当能创建 D3D11 设备");
        let make_desc = |w, h| D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut cache = None;
        let d1 = make_desc(320, 240);
        let first = ensure_staging_texture(&device, &mut cache, &d1).expect("首次创建 staging");
        let second = ensure_staging_texture(&device, &mut cache, &d1).expect("同尺寸应复用");
        assert_eq!(
            first.as_raw(),
            second.as_raw(),
            "同尺寸帧必须复用同一 staging 纹理"
        );

        let d2 = make_desc(640, 480);
        let resized = ensure_staging_texture(&device, &mut cache, &d2).expect("改尺寸应重建");
        assert_ne!(
            first.as_raw(),
            resized.as_raw(),
            "尺寸变化后应当重建 staging 纹理"
        );
        let resized_again =
            ensure_staging_texture(&device, &mut cache, &d2).expect("新尺寸后续帧应复用");
        assert_eq!(resized.as_raw(), resized_again.as_raw());
    }

    /// 找一个可见的、不是本应用自己的窗口来做被摄对象
    fn some_window() -> Option<(isize, String)> {
        let windows = xcap::Window::all().ok()?;
        for window in windows {
            let title = window.title().unwrap_or_default();
            if title.trim().is_empty() || title.contains("snapshot") {
                continue;
            }
            if window.width().unwrap_or(0) < 320 || window.height().unwrap_or(0) < 240 {
                continue;
            }
            if let Ok(id) = window.id() {
                return Some((id as isize, title));
            }
        }
        None
    }

    /// 真机录一段。默认 ignore——它会在临时目录留下一个 MP4，且依赖当前有可见窗口。
    #[test]
    #[ignore]
    fn records_a_real_window_to_mp4() {
        let Some((hwnd, title)) = some_window() else {
            eprintln!("没有找到可用的窗口，跳过");
            return;
        };
        let output = std::env::temp_dir().join("snapshot-wgc-test.mp4");
        let _ = std::fs::remove_file(&output);

        eprintln!("录制目标：{title}");
        let active = start(hwnd, true, false, false, &output).expect("启动录制失败");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let (path, frames) = active.stop().expect("停止录制失败");

        let bytes = std::fs::metadata(&path).expect("产物不存在").len();
        eprintln!("产物：{} 字节，{} 帧 → {}", bytes, frames, path.display());
        assert!(bytes > 20_000, "文件太小，多半没写进帧：{bytes} 字节");

        // MP4 的 moov 要在 Finalize 时补上，没有它播放器读不了
        let head = std::fs::read(&path).expect("读取产物失败");
        let has_moov = head.windows(4).any(|w| w == b"moov");
        assert!(has_moov, "缺少 moov box，文件没有正常收尾");
    }

    /// 单独验采集那一环：抓一帧存成 PNG，肉眼确认不是黑屏
    #[test]
    #[ignore]
    fn captures_one_visible_frame() {
        let Some((hwnd, title)) = some_window() else {
            eprintln!("没有找到可用的窗口，跳过");
            return;
        };
        eprintln!("采集目标：{title}");

        let output = std::env::temp_dir().join("snapshot-wgc-probe.mp4");
        let _ = std::fs::remove_file(&output);
        let active = start(hwnd, false, false, false, &output).expect("启动采集失败");
        std::thread::sleep(std::time::Duration::from_millis(600));

        // 借录制链路里那张 staging 纹理之外，单独再抓一次当前窗口内容做对照
        let png = std::env::temp_dir().join("snapshot-wgc-probe.png");
        let window = xcap::Window::all()
            .ok()
            .and_then(|list| list.into_iter().find(|w| w.id().ok() == Some(hwnd as u32)));
        if let Some(window) = window {
            if let Ok(image) = window.capture_image() {
                let _ = image.save(&png);
                eprintln!("对照图：{}", png.display());
            }
        }
        let _ = active.stop();
    }
}

/// 解一帧出来做验证用。只给测试调用：把录好的 MP4 第一帧解成 BGRA。
#[cfg(test)]
fn decode_first_frame(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    use windows::Win32::Media::MediaFoundation::{
        MFCreateSourceReaderFromURL, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    };
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1).map_err(|e| err("解码属性", e))?;
        let attributes = attributes.ok_or("解码属性")?;
        attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
            .ok();
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attributes)
            .map_err(|e| err("打开录制文件", e))?;

        let want = MFCreateMediaType().map_err(|e| err("解码格式", e))?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok();
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok();
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &want)
            .map_err(|e| err("设置解码格式", e))?;

        let current = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .map_err(|e| err("读取解码格式", e))?;
        let size = current
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|e| err("读取尺寸", e))?;
        let width = (size >> 32) as u32;
        let height = (size & 0xFFFF_FFFF) as u32;

        let mut flags = 0u32;
        let mut timestamp = 0i64;
        let mut sample = None;
        reader
            .ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                Some(&mut timestamp),
                Some(&mut sample),
            )
            .map_err(|e| err("读取帧", e))?;
        let sample = sample.ok_or("没有解出帧")?;
        let buffer = sample
            .ConvertToContiguousBuffer()
            .map_err(|e| err("取帧缓冲", e))?;
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut length = 0u32;
        buffer
            .Lock(&mut data, None, Some(&mut length))
            .map_err(|e| err("锁定帧缓冲", e))?;
        let pixels = std::slice::from_raw_parts(data, length as usize).to_vec();
        buffer.Unlock().ok();
        Ok((width, height, pixels))
    }
}

#[cfg(test)]
mod decode_tests {
    use super::*;

    /// 把一张图压成 N 段的逐行亮度曲线。比两个粗糙的平均值稳得多：
    /// 窗口内容在垂直方向偏均匀时，两段平均值的差落在噪声里，判不出方向。
    fn row_profile(
        height: u32,
        width: u32,
        buckets: usize,
        get: &dyn Fn(u32, u32) -> f64,
    ) -> Vec<f64> {
        let mut profile = vec![0.0; buckets];
        for (bucket, bucket_profile) in profile.iter_mut().enumerate() {
            let from = height as usize * bucket / buckets;
            let to = (height as usize * (bucket + 1) / buckets).max(from + 1);
            let mut sum = 0.0;
            let mut count = 0.0;
            for y in (from..to.min(height as usize)).step_by(3) {
                for x in (0..width).step_by(16) {
                    sum += get(x, y as u32);
                    count += 1.0;
                }
            }
            *bucket_profile = if count == 0.0 { 0.0 } else { sum / count };
        }
        profile
    }

    fn distance(a: &[f64], b: &[f64]) -> f64 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum()
    }

    /// 端到端验证方向：解出的首帧与实拍的逐行亮度曲线应当同向。
    /// 若上下颠倒，曲线会与实拍的倒序更接近。
    #[test]
    #[ignore]
    fn recorded_frame_is_not_upside_down() {
        let windows = xcap::Window::all().expect("枚举窗口失败");
        let Some(window) = windows.into_iter().find(|w| {
            let title = w.title().unwrap_or_default();
            !title.trim().is_empty()
                && !title.contains("snapshot")
                && w.width().unwrap_or(0) >= 320
                && w.height().unwrap_or(0) >= 240
        }) else {
            eprintln!("没有可用窗口，跳过");
            return;
        };
        let hwnd = window.id().expect("取窗口 id 失败") as isize;
        eprintln!("对象：{}", window.title().unwrap_or_default());

        let output = std::env::temp_dir().join("snapshot-wgc-orient.mp4");
        let _ = std::fs::remove_file(&output);
        let active = start(hwnd, false, false, false, &output).expect("启动录制失败");
        // 解出来的是首帧，实拍也要尽早抓，否则期间内容变了会污染比对
        std::thread::sleep(std::time::Duration::from_millis(250));
        let truth = window.capture_image().expect("实拍失败");
        std::thread::sleep(std::time::Duration::from_millis(400));
        let (path, frames) = active.stop().expect("停止录制失败");
        eprintln!("写入 {frames} 帧");

        let (width, height, pixels) = decode_first_frame(&path).expect("解码失败");
        eprintln!(
            "解出 {width}x{height}，实拍 {}x{}",
            truth.width(),
            truth.height()
        );

        const BUCKETS: usize = 48;
        let usable_w = width.min(truth.width());
        let decoded = row_profile(height, usable_w, BUCKETS, &|x, y| {
            let i = (y as usize * width as usize + x as usize) * 4;
            if i + 2 < pixels.len() {
                (pixels[i] as f64 + pixels[i + 1] as f64 + pixels[i + 2] as f64) / 3.0
            } else {
                0.0
            }
        });
        let actual = row_profile(truth.height().min(height), usable_w, BUCKETS, &|x, y| {
            let p = truth.get_pixel(x.min(truth.width() - 1), y.min(truth.height() - 1));
            (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0
        });

        let mut reversed = actual.clone();
        reversed.reverse();
        let aligned = distance(&decoded, &actual);
        let flipped = distance(&decoded, &reversed);
        eprintln!("逐行曲线距离：同向 {aligned:.1} / 翻转 {flipped:.1}");
        assert!(
            aligned < flipped,
            "录出来的画面上下颠倒了：同向 {aligned:.1} 应当小于翻转 {flipped:.1}"
        );
    }
}

#[cfg(test)]
mod frame_yield_tests {
    use super::*;

    /// 诊断用：对若干后台窗口各录一小段，看各自产出多少帧。
    /// 假设是 FrameArrived 只在窗口重绘时触发，静止/被遮挡的窗口会是 0 帧。
    #[test]
    #[ignore]
    fn reports_frame_yield_per_window() {
        let windows = xcap::Window::all().expect("枚举窗口失败");
        let mut checked = 0;
        for window in windows {
            let title = window.title().unwrap_or_default();
            if title.trim().is_empty() || title.contains("snapshot") {
                continue;
            }
            if window.width().unwrap_or(0) < 320 || window.height().unwrap_or(0) < 240 {
                continue;
            }
            let Ok(id) = window.id() else { continue };
            let minimized = window.is_minimized().unwrap_or(false);

            let output = std::env::temp_dir().join(format!("snapshot-yield-{id}.mp4"));
            let _ = std::fs::remove_file(&output);
            match start(id as isize, false, false, false, &output) {
                Ok(active) => {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    let stopped = active.stop();
                    let (path, frames) = match stopped {
                        Ok(value) => value,
                        Err(error) => {
                            eprintln!("   -  零帧或收尾失败：{error}  {title}");
                            continue;
                        }
                    };
                    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    eprintln!(
                        "{:>4} 帧  {:>9} 字节  最小化={:<5}  {}",
                        frames,
                        bytes,
                        minimized,
                        title.chars().take(46).collect::<String>()
                    );
                    let _ = std::fs::remove_file(&path);
                }
                Err(error) => eprintln!("   -  启动失败：{error}  {title}"),
            }
            checked += 1;
            if checked >= 6 {
                break;
            }
        }
        if checked == 0 {
            // 桌面上没有可测窗口是环境状态，不是回归——诊断用例不该因此变红
            eprintln!("没有找到可测的窗口，跳过");
        }
    }
}

#[cfg(test)]
mod minimized_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, ShowWindow, SW_MINIMIZE, SW_RESTORE,
    };

    /// 最小化的窗口到底能不能录？实测：把目标最小化、录一小段、立刻还原。
    #[test]
    #[ignore]
    fn measures_frame_yield_while_minimized() {
        let windows = xcap::Window::all().expect("枚举窗口失败");
        let Some(window) = windows.into_iter().find(|w| {
            let title = w.title().unwrap_or_default();
            !title.trim().is_empty()
                && !title.contains("snapshot")
                && !w.is_minimized().unwrap_or(false)
                && w.width().unwrap_or(0) >= 320
                && w.height().unwrap_or(0) >= 240
        }) else {
            eprintln!("没有可用窗口，跳过");
            return;
        };
        let id = window.id().expect("取窗口 id 失败");
        let handle = id as usize as *mut core::ffi::c_void;
        eprintln!("对象：{}", window.title().unwrap_or_default());

        // 先量一次正常状态做对照
        let baseline = record_and_count(id as isize, "baseline");

        unsafe { ShowWindow(handle, SW_MINIMIZE) };
        std::thread::sleep(std::time::Duration::from_millis(500));
        let minimized_now = unsafe { IsIconic(handle) } != 0;
        let minimized = record_and_count(id as isize, "minimized");
        // 不论上面结果如何都要还原，别把用户的窗口留在最小化状态
        unsafe { ShowWindow(handle, SW_RESTORE) };

        eprintln!("确实处于最小化：{minimized_now}");
        eprintln!("正常状态 {baseline} 帧 / 最小化 {minimized} 帧");
        assert!(minimized_now, "没能把窗口最小化，这次测量无效");
        assert!(baseline > 0, "正常状态都没帧，环境有问题");
        // 钉住这个事实：最小化就是拿不到帧，所以上层必须先还原再录
        assert_eq!(
            minimized, 0,
            "最小化窗口本不该产出帧，行为若变了要重新审视还原逻辑"
        );
        assert!(!is_minimized(id as isize), "测完应当已还原");
    }

    fn record_and_count(hwnd: isize, tag: &str) -> u64 {
        let output = std::env::temp_dir().join(format!("snapshot-min-{tag}.mp4"));
        let _ = std::fs::remove_file(&output);
        match start(hwnd, false, false, false, &output) {
            Ok(active) => {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                match active.stop() {
                    Ok((path, frames)) => {
                        let _ = std::fs::remove_file(&path);
                        frames
                    }
                    Err(error) => {
                        eprintln!("{tag} 停止时没有有效帧：{error}");
                        0
                    }
                }
            }
            Err(error) => {
                eprintln!("{tag} 启动失败：{error}");
                0
            }
        }
    }
}

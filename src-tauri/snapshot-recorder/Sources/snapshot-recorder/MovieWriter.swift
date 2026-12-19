import AVFoundation
import VideoToolbox

struct MovieFormat {
    let width: Int
    let height: Int
    let systemAudio: Bool
    let microphone: Bool

    var bitRate: Int { min(max(width * height * 5, 2_000_000), 24_000_000) }
    static let fps = 30
    static let fragmentSeconds = 2
}

// Keep the hardware session separate from the file writer. A driver failure
// must not put the AVAssetWriter holding all previous fragments in .failed.
final class HardwareH264 {
    // Keep all driver calls on the encoder queue. Creation and teardown can
    // block just like encoding a frame.
    private final class State {
        var session: VTCompressionSession?
    }
    private let state = State()
    private let queue = DispatchQueue(label: "com.appsnapshot.snapshot-recorder.h264", qos: .userInitiated)

    init?(_ format: MovieFormat) {
        // Choose the encoder before starting ScreenCaptureKit. Waiting for a
        // hung driver on the first captured frame would freeze the opening.
        let ready = DispatchSemaphore(value: 0)
        queue.async { [state] in
            state.session = Self.makeSession(format)
            ready.signal()
        }
        guard ready.wait(timeout: .now() + 1) == .success, state.session != nil else { return nil }
    }

    private static func makeSession(_ format: MovieFormat) -> VTCompressionSession? {
        var encoder: VTCompressionSession?
        let specification = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true]
        let result = VTCompressionSessionCreate(
            allocator: nil, width: Int32(format.width), height: Int32(format.height),
            codecType: kCMVideoCodecType_H264, encoderSpecification: specification as CFDictionary,
            imageBufferAttributes: nil, compressedDataAllocator: nil,
            outputCallback: nil, refcon: nil, compressionSessionOut: &encoder
        )
        guard result == noErr, let encoder else { return nil }
        let properties: [CFString: Any] = [
            kVTCompressionPropertyKey_RealTime: true,
            kVTCompressionPropertyKey_AverageBitRate: format.bitRate,
            kVTCompressionPropertyKey_ExpectedFrameRate: MovieFormat.fps,
            kVTCompressionPropertyKey_AllowFrameReordering: false,
            kVTCompressionPropertyKey_MaxKeyFrameInterval: MovieFormat.fps * MovieFormat.fragmentSeconds,
            kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration: MovieFormat.fragmentSeconds,
            kVTCompressionPropertyKey_ProfileLevel: kVTProfileLevel_H264_High_AutoLevel,
        ]
        guard VTSessionSetProperties(encoder, propertyDictionary: properties as CFDictionary) == noErr,
              VTCompressionSessionPrepareToEncodeFrames(encoder) == noErr else {
            VTCompressionSessionInvalidate(encoder)
            return nil
        }
        return encoder
    }

    func invalidate() {
        queue.async { [state] in
            guard let session = state.session else { return }
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(session)
            state.session = nil
        }
    }

    deinit { invalidate() }

    // Keep each source until its packet has been accepted. A late callback
    // can only complete its own frame, never write to a replacement file.
    final class Frame {
        enum Result { case pending, encoded(CMSampleBuffer), failed }
        let sample: CMSampleBuffer
        private let deadline = DispatchTime.now() + .milliseconds(250)
        private let ready = DispatchSemaphore(value: 0)
        private var packet: CMSampleBuffer?

        init(_ sample: CMSampleBuffer) {
            self.sample = sample
        }

        fileprivate func complete(_ packet: CMSampleBuffer?) {
            self.packet = packet
            ready.signal()
        }

        func result(wait: Bool) -> Result {
            let until = wait ? deadline : min(.now(), deadline)
            guard ready.wait(timeout: until) == .success else {
                return until < deadline ? .pending : .failed
            }
            guard let packet, packet.formatDescription != nil else { return .failed }
            return .encoded(packet)
        }
    }

    func submit(_ sample: CMSampleBuffer, first: Bool) -> Frame {
        let frame = Frame(sample)
        // Some drivers block in EncodeFrame itself. Include that time in the
        // deadline and keep driver calls off both capture queues.
        queue.async { [state] in
            guard let session = state.session, let image = frame.sample.imageBuffer else {
                return frame.complete(nil)
            }
            let status = VTCompressionSessionEncodeFrame(
                session, imageBuffer: image, presentationTimeStamp: frame.sample.presentationTimeStamp,
                duration: frame.sample.duration, frameProperties: nil, infoFlagsOut: nil
            ) { status, flags, buffer in
                frame.complete(status == noErr && !flags.contains(.frameDropped) ? buffer : nil)
            }
            if status != noErr {
                frame.complete(nil)
            } else if first {
                // The writer needs the H.264 format before capture can signal
                // readiness. A static window may never supply a second frame.
                VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            }
        }
        return frame
    }
}

final class MovieWriter {
    private let writer: AVAssetWriter
    let video: AVAssetWriterInput
    private let systemAudio: AVAssetWriterInput?
    private let microphone: AVAssetWriterInput?
    private let finished = DispatchSemaphore(value: 0)
    private var audioEnd = CMTime.invalid

    init(url: URL, format: MovieFormat, compressed: CMFormatDescription?, start: CMTime) throws {
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        writer.movieFragmentInterval = CMTime(seconds: Double(MovieFormat.fragmentSeconds), preferredTimescale: 600)
        if let compressed {
            video = AVAssetWriterInput(mediaType: .video, outputSettings: nil, sourceFormatHint: compressed)
        } else {
            // Explicitly exclude the hardware that just failed. AVAssetWriter
            // can otherwise select that very same session again.
            video = AVAssetWriterInput(mediaType: .video, outputSettings: [
                AVVideoCodecKey: AVVideoCodecType.h264,
                AVVideoWidthKey: format.width,
                AVVideoHeightKey: format.height,
                AVVideoEncoderSpecificationKey: [
                    kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: false,
                ],
                AVVideoCompressionPropertiesKey: [
                    AVVideoAverageBitRateKey: format.bitRate,
                    AVVideoExpectedSourceFrameRateKey: MovieFormat.fps,
                    AVVideoAllowFrameReorderingKey: false,
                    AVVideoMaxKeyFrameIntervalKey: MovieFormat.fps * MovieFormat.fragmentSeconds,
                    AVVideoMaxKeyFrameIntervalDurationKey: MovieFormat.fragmentSeconds,
                    AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
                ],
            ])
        }
        video.expectsMediaDataInRealTime = true
        guard writer.canAdd(video) else {
            throw RecorderError(message: "系统编码器拒绝当前窗口的视频参数")
        }
        writer.add(video)

        func makeAudioInput(_ writer: AVAssetWriter) throws -> AVAssetWriterInput {
            let input = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC,
                AVSampleRateKey: 48_000,
                AVNumberOfChannelsKey: 2,
                AVEncoderBitRateKey: 160_000,
            ])
            input.expectsMediaDataInRealTime = true
            guard writer.canAdd(input) else {
                throw RecorderError(message: "系统编码器拒绝当前 AAC 音频参数")
            }
            writer.add(input)
            return input
        }
        systemAudio = format.systemAudio ? try makeAudioInput(writer) : nil
        microphone = format.microphone ? try makeAudioInput(writer) : nil
        guard writer.startWriting() else {
            throw RecorderError(message: "无法启动 H.264 写入：\(errorMessage)")
        }
        writer.startSession(atSourceTime: start)
    }

    var failed: Bool { writer.status == .failed }
    var errorMessage: String { writer.error?.localizedDescription ?? "录制文件写入失败" }

    // Replaying accepted frames after a switch can temporarily fill an input.
    // Appending while it is full raises an Objective-C exception.
    private func waitForInput(_ input: AVAssetWriterInput) -> Bool {
        if input.isReadyForMoreMediaData { return true }
        let deadline = DispatchTime.now() + 1
        while !input.isReadyForMoreMediaData && !failed && DispatchTime.now() < deadline {
            Thread.sleep(forTimeInterval: 0.001)
        }
        return input.isReadyForMoreMediaData
    }

    func appendVideo(_ sample: CMSampleBuffer) throws {
        guard waitForInput(video), video.append(sample) else {
            throw RecorderError(message: "写入视频帧失败：\(errorMessage)")
        }
    }

    func appendAudio(_ sample: CMSampleBuffer, microphone isMicrophone: Bool, buffered: Bool = false) throws {
        guard let input = isMicrophone ? microphone : systemAudio else { return }
        if !buffered, !input.isReadyForMoreMediaData { return }
        guard waitForInput(input), input.append(sample) else {
            throw RecorderError(message: "写入音频失败：\(errorMessage)")
        }
        let end = sample.presentationTimeStamp + sample.duration
        if end.isValid, !audioEnd.isValid || end > audioEnd { audioEnd = end }
    }

    // Close the first MP4 in parallel with the next segment. Waiting here
    // would stall both ScreenCaptureKit queues during the transition.
    func close(at time: CMTime) {
        guard writer.status == .writing else {
            finished.signal()
            return
        }
        if time.isValid {
            writer.endSession(atSourceTime: audioEnd.isValid ? max(time, audioEnd) : time)
        }
        video.markAsFinished()
        systemAudio?.markAsFinished()
        microphone?.markAsFinished()
        writer.finishWriting { [finished] in finished.signal() }
    }

    func waitForClose(until deadline: DispatchTime) throws {
        guard finished.wait(timeout: deadline) == .success else {
            throw RecorderError(message: "等待 MP4 封装完成超时")
        }
        guard writer.status == .completed else {
            throw RecorderError(message: "MP4 封装失败：\(errorMessage)")
        }
    }
}

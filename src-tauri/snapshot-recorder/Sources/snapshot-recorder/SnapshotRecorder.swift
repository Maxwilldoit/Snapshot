// snapshot-recorder —— macOS ScreenCaptureKit 窗口录制 / 无感截图 sidecar
//
// 协议：
//   snapshot-recorder --probe
//   snapshot-recorder --list-windows
//   snapshot-recorder --window-id <CGWindowID> --output <file.mp4> [--include-cursor]
//   snapshot-recorder --screenshot --window-id <CGWindowID> [--include-cursor]
//
// 成功收到并写入首帧后 stdout 输出一行 `READY <width> <height>`；stdin 收到 `q` 或
// EOF 后停止并封装 MP4。启动失败时 stdout 输出 `ERROR <message>`，同时以非零状态退出。

import AVFoundation
import AppKit
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

struct RecorderError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

func emit(_ line: String) {
    guard let data = (line + "\n").data(using: .utf8) else { return }
    try? FileHandle.standardOutput.write(contentsOf: data)
}

func emitError(_ message: String) {
    guard let data = (message + "\n").data(using: .utf8) else { return }
    try? FileHandle.standardError.write(contentsOf: data)
}

struct Arguments {
    let windowID: CGWindowID
    let outputURL: URL
    let includeCursor: Bool
    let includeSystemAudio: Bool
    let includeMicrophone: Bool

    static func parse(_ values: [String]) throws -> Arguments {
        var windowID: CGWindowID?
        var outputPath: String?
        var includeCursor = false
        var includeSystemAudio = false
        var includeMicrophone = false
        var index = 1
        while index < values.count {
            switch values[index] {
            case "--window-id":
                index += 1
                guard index < values.count, let raw = UInt32(values[index]) else {
                    throw RecorderError(message: "--window-id 缺少有效的窗口编号")
                }
                windowID = raw
            case "--output":
                index += 1
                guard index < values.count, !values[index].isEmpty else {
                    throw RecorderError(message: "--output 缺少输出路径")
                }
                outputPath = values[index]
            case "--include-cursor":
                includeCursor = true
            case "--system-audio":
                includeSystemAudio = true
            case "--microphone":
                includeMicrophone = true
            default:
                throw RecorderError(message: "未知参数：\(values[index])")
            }
            index += 1
        }

        guard let windowID else {
            throw RecorderError(message: "缺少 --window-id")
        }
        guard let outputPath else {
            throw RecorderError(message: "缺少 --output")
        }
        return Arguments(
            windowID: windowID,
            outputURL: URL(fileURLWithPath: outputPath),
            includeCursor: includeCursor,
            includeSystemAudio: includeSystemAudio,
            includeMicrophone: includeMicrophone
        )
    }
}

final class RecordingCoordinator: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private let outputURL: URL
    private let format: MovieFormat
    private(set) var hardware: HardwareH264?
    private var writer: MovieWriter?
    private typealias Audio = SoftwareStart.Audio
    private var pending: [(frame: HardwareH264.Frame, audio: [Audio])] = []
    private var opening: SoftwareStart?
    private var previous: MovieWriter?
    private let lock = NSLock()
    private let readySignal = DispatchSemaphore(value: 0)
    private let stopSignal = DispatchSemaphore(value: 0)
    private var readySignaled = false
    private var stopSignaled = false
    private var finishing = false
    private var failure: String?
    private var sessionStartTime = CMTime.invalid
    private var sessionStartUptimeNanoseconds: UInt64?
    private var lastSampleBuffer: CMSampleBuffer?
    private var lastPresentationTime = CMTime.invalid

    init(outputURL: URL, width: Int, height: Int, includeSystemAudio: Bool, includeMicrophone: Bool) {
        self.outputURL = outputURL
        format = MovieFormat(width: width, height: height, systemAudio: includeSystemAudio, microphone: includeMicrophone)
        hardware = HardwareH264(format)
        super.init()
    }

    func stream(
        _ stream: SCStream,
        didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
        of outputType: SCStreamOutputType
    ) {
        append(sampleBuffer, of: outputType)
    }

    func append(_ sampleBuffer: CMSampleBuffer, of outputType: SCStreamOutputType) {
        guard sampleBuffer.isValid, sampleBuffer.dataReadiness == .ready else {
            return
        }

        lock.lock()
        defer { lock.unlock() }
        guard !finishing, !stopSignaled, failure == nil else { return }
        if let writer, writer.failed {
            recordFailureLocked(writer.errorMessage)
            return
        }

        let isMicrophoneOutput: Bool
        if #available(macOS 15.0, *) {
            isMicrophoneOutput = outputType == .microphone
        } else {
            isMicrophoneOutput = false
        }
        if outputType == .audio || isMicrophoneOutput {
            guard drainVideo() else { return }
            // Route both inputs by timestamp, even if the video packet which
            // decides the file boundary hasn't returned from the driver yet.
            if let index = pending.lastIndex(where: {
                $0.frame.sample.presentationTimeStamp <= sampleBuffer.presentationTimeStamp
            }) {
                pending[index].audio.append((sampleBuffer, isMicrophoneOutput))
            } else {
                appendAudio((sampleBuffer, isMicrophoneOutput))
            }
            return
        }

        guard outputType == .screen, sampleBuffer.imageBuffer != nil else { return }
        if lastPresentationTime.isValid, sampleBuffer.presentationTimeStamp <= lastPresentationTime { return }
        guard appendVideo(sampleBuffer) else { return }
        lastSampleBuffer = sampleBuffer
        lastPresentationTime = sampleBuffer.presentationTimeStamp
        if !readySignaled {
            readySignaled = true
            readySignal.signal()
        }
    }

    private func appendAudio(_ audio: Audio) {
        if let opening {
            opening.audio.append(audio)
            return
        }
        do { try writer?.appendAudio(audio.sample, microphone: audio.microphone) }
        catch { recordFailureLocked(error.localizedDescription) }
    }

    private func appendVideo(_ sample: CMSampleBuffer) -> Bool {
        if opening != nil {
            guard drainVideo() else { return false }
            if let opening {
                if opening.buffer(sample) { return true }
                // A frame too large to detach safely must wait for handoff.
                guard drainVideo(wait: true) else { return false }
            }
        }
        if let writer, !writer.video.isReadyForMoreMediaData { return false }
        guard let hardware else { return writeVideo(sample, packet: nil) }
        let frame = hardware.submit(sample, first: writer == nil)
        pending.append((frame, []))
        return drainVideo(wait: writer == nil || finishing, optionalStill: finishing)
    }

    // Under the same lock as both audio inputs. Permit two frames in flight:
    // waiting for every callback serializes capture with the hardware encoder.
    // On failure, retry all uncommitted frames and their audio in source order.
    private func drainVideo(wait: Bool = false, optionalStill: Bool = false) -> Bool {
        if let opening {
            do {
                guard let ready = try opening.take(wait: wait) else { return true }
                writer = ready
                self.opening = nil
            } catch {
                self.opening = nil
                recordFailureLocked(error.localizedDescription)
                return false
            }
        }
        while let next = pending.first {
            let sample = next.frame.sample
            var packet: CMSampleBuffer?
            if hardware != nil {
                switch next.frame.result(wait: wait || pending.count > 2) {
                case .pending: return true
                case .encoded(let data): packet = data
                case .failed:
                    // Never split for an optional final still, a capture error
                    // or a failed write. Leave the original file intact.
                    guard !optionalStill, failure == nil, writer?.failed != true else {
                        for item in pending { item.audio.forEach(appendAudio) }
                        pending.removeAll()
                        return false
                    }
                    hardware = nil
                    emitError("H.264 硬件编码不可用，切换到软件编码")
                    if let writer {
                        previous = writer
                        self.writer = nil
                        let url = outputURL.deletingPathExtension().appendingPathExtension("software.mp4")
                        opening = SoftwareStart(previous: writer, url: url, format: format, frames: pending)
                        pending.removeAll()
                        return drainVideo(wait: wait)
                    }
                }
            }
            pending.removeFirst()
            guard writeVideo(sample, packet: packet) else { return false }
            next.audio.forEach(appendAudio)
        }
        return true
    }

    private func writeVideo(_ sample: CMSampleBuffer, packet: CMSampleBuffer?) -> Bool {
        let time = sample.presentationTimeStamp
        if writer == nil {
            do {
                writer = try MovieWriter(url: outputURL, format: format, compressed: packet?.formatDescription, start: time)
            } catch {
                recordFailureLocked(error.localizedDescription)
                return false
            }
            if !sessionStartTime.isValid {
                sessionStartTime = time
                sessionStartUptimeNanoseconds = DispatchTime.now().uptimeNanoseconds
            }
        }
        guard let writer else { return false }
        do { try writer.appendVideo(packet ?? sample) }
        catch {
            recordFailureLocked(error.localizedDescription)
            return false
        }
        return true
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        recordFailure("ScreenCaptureKit 已停止：\(error.localizedDescription)")
    }

    func waitUntilReady(timeout: TimeInterval) -> Bool {
        readySignal.wait(timeout: .now() + timeout) == .success
    }

    func waitUntilStopRequested() {
        while stopSignal.wait(timeout: .now() + 1) == .timedOut {
            checkpoint()
        }
    }

    // Static windows can produce no new frames for hours. Advance the writer
    // only during those gaps. Leave headroom for in-flight capture callbacks.
    func checkpoint(now: UInt64 = DispatchTime.now().uptimeNanoseconds) {
        lock.lock()
        defer { lock.unlock() }
        guard !stopSignaled, !finishing, let start = sessionStartUptimeNanoseconds, now >= start else { return }
        guard drainVideo(), let writer else { return }
        if writer.failed {
            recordFailureLocked(writer.errorMessage)
            return
        }
        let elapsed = Double(now - start) / 1_000_000_000
        let time = sessionStartTime + CMTime(seconds: elapsed - 0.25, preferredTimescale: 600)
        guard let lastSampleBuffer, (time - lastPresentationTime).seconds >= 0.75,
              writer.video.isReadyForMoreMediaData else { return }
        if appendStill(lastSampleBuffer, at: time) {
            lastPresentationTime = time
        } else {
            recordFailureLocked(writer.errorMessage)
        }
    }

    private func appendStill(_ buffer: CMSampleBuffer, at time: CMTime) -> Bool {
        var timing = CMSampleTimingInfo(
            duration: CMTime(value: 1, timescale: 30),
            presentationTimeStamp: time, decodeTimeStamp: .invalid
        )
        var sample: CMSampleBuffer?
        let status = CMSampleBufferCreateCopyWithNewTiming(
            allocator: kCFAllocatorDefault, sampleBuffer: buffer, sampleTimingEntryCount: 1,
            sampleTimingArray: &timing, sampleBufferOut: &sample
        )
        guard status == noErr, let sample else { return false }
        return appendVideo(sample)
    }

    func requestStop() {
        lock.lock()
        signalStopLocked()
        lock.unlock()
    }

    func failureMessage() -> String? {
        lock.lock()
        defer { lock.unlock() }
        return failure
    }

    func finish(stopping streams: [SCStream] = []) throws {
        // ScreenCaptureKit can lose its stop reply after a long recording.
        // Seal the files independently. This single-recording helper exits
        // after finalization, releasing even an unresponsive capture session.
        let stopped = DispatchGroup()
        let stopDeadline = DispatchTime.now() + 1
        for stream in streams {
            stopped.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                stream.stopCapture { error in
                    if let error { self.recordFailure("停止 ScreenCaptureKit 失败：\(error.localizedDescription)") }
                    stopped.leave()
                }
            }
        }

        lock.lock()
        finishing = true
        // Closing the encoder can take several frame intervals. Don't put
        // that wait into the movie as an extra frozen tail.
        let stoppedAt = DispatchTime.now().uptimeNanoseconds
        // A stopped capture stream can still have a healthy writer. Drain it
        // before reporting the failure. Never cancel or delete the first part.
        if writer?.failed != true, drainVideo(wait: true), let writer, let buffer = lastSampleBuffer,
           let start = sessionStartUptimeNanoseconds {
            let elapsed = Double(stoppedAt - start) / 1_000_000_000
            let duration = CMTime(value: 1, timescale: CMTimeScale(MovieFormat.fps))
            let end = max(sessionStartTime + CMTime(seconds: elapsed, preferredTimescale: 600),
                          lastPresentationTime + duration)
            // Static windows can stop producing frames long before the user
            // stops. Repeat the last frame at the real end of the session.
            let appended = writer.video.isReadyForMoreMediaData && appendStill(buffer, at: end)
            self.writer?.close(at: appended ? end + duration : end)
        } else {
            writer?.close(at: lastPresentationTime)
        }
        let current = writer
        let first = previous
        let existingFailure = failure
        lock.unlock()

        let deadline = DispatchTime.now() + 30
        var error = existingFailure
        for part in [first, current].compactMap({ $0 }) {
            do { try part.waitForClose(until: deadline) }
            catch let closeError { error = error ?? closeError.localizedDescription }
        }
        if stopped.wait(timeout: stopDeadline) == .timedOut {
            emitError("ScreenCaptureKit 未确认停止，录制组件即将退出")
        }
        if let error = error ?? failureMessage() { throw RecorderError(message: error) }
        if current == nil { throw RecorderError(message: "没有收到可写入的视频帧") }
    }

    func recordFailure(_ message: String) {
        lock.lock()
        recordFailureLocked(message)
        lock.unlock()
    }

    private func recordFailureLocked(_ message: String) {
        if failure == nil {
            failure = message
        }
        if !readySignaled {
            readySignaled = true
            readySignal.signal()
        }
        signalStopLocked()
    }

    private func signalStopLocked() {
        if !stopSignaled {
            stopSignaled = true
            stopSignal.signal()
        }
    }
}

func evenPixelSize(_ value: CGFloat, scale: CGFloat) -> Int {
    let pixels = max(Int((value * scale).rounded()), 2)
    return pixels.isMultiple(of: 2) ? pixels : pixels + 1
}

func runRecording(arguments: Arguments) async throws {
    guard CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() else {
        throw RecorderError(
            message: "未获得屏幕录制权限。请在系统设置 → 隐私与安全性 → 屏幕与系统音频录制中允许 snapshot；开发模式可能显示 snapshot-recorder 或当前终端。授权后请重新启动应用。"
        )
    }

    if arguments.includeMicrophone {
        guard #available(macOS 15.0, *) else {
            throw RecorderError(message: "麦克风录制需要 macOS 15 或更高版本")
        }
        let status = AVCaptureDevice.authorizationStatus(for: .audio)
        let authorized: Bool
        if status == .notDetermined {
            authorized = await AVCaptureDevice.requestAccess(for: .audio)
        } else {
            authorized = status == .authorized
        }
        guard authorized else {
            throw RecorderError(message: "未获得麦克风权限。请在系统设置 → 隐私与安全性 → 麦克风中允许应用快照")
        }
    }

    let content: SCShareableContent
    do {
        content = try await SCShareableContent.excludingDesktopWindows(
            false,
            onScreenWindowsOnly: false
        )
    } catch {
        throw RecorderError(message: "读取可录制窗口失败：\(error.localizedDescription)")
    }
    guard let listed = content.windows.first(where: { $0.windowID == arguments.windowID }) else {
        throw RecorderError(message: "目标窗口已关闭或系统不再允许录制")
    }
    let window = try await restoredForRecording(listed)
    guard window.isOnScreen,
          window.frame.width >= 80,
          window.frame.height >= 80 else {
        throw RecorderError(message: "目标是菜单栏图标、辅助小窗或已离开屏幕，请重新选择应用内容窗口")
    }

    let filter = SCContentFilter(desktopIndependentWindow: window)
    let scale = max(CGFloat(filter.pointPixelScale), 1)
    let width = evenPixelSize(window.frame.width, scale: scale)
    let height = evenPixelSize(window.frame.height, scale: scale)

    let configuration = SCStreamConfiguration()
    configuration.width = width
    configuration.height = height
    configuration.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(MovieFormat.fps))
    configuration.pixelFormat = kCVPixelFormatType_32BGRA
    configuration.queueDepth = 5
    configuration.showsCursor = arguments.includeCursor
    configuration.scalesToFit = true
    configuration.captureResolution = .best
    configuration.ignoreShadowsSingleWindow = true
    configuration.shouldBeOpaque = true
    configuration.capturesAudio = false

    try FileManager.default.createDirectory(
        at: arguments.outputURL.deletingLastPathComponent(),
        withIntermediateDirectories: true
    )
    let coordinator = RecordingCoordinator(
        outputURL: arguments.outputURL,
        width: width,
        height: height,
        includeSystemAudio: arguments.includeSystemAudio,
        includeMicrophone: arguments.includeMicrophone
    )
    let stream = SCStream(filter: filter, configuration: configuration, delegate: coordinator)
    let captureQueue = DispatchQueue(label: "com.appsnapshot.snapshot-recorder.frames")
    try stream.addStreamOutput(coordinator, type: .screen, sampleHandlerQueue: captureQueue)

    do {
        try await stream.startCapture()
    } catch {
        throw RecorderError(message: "启动 ScreenCaptureKit 失败：\(error.localizedDescription)")
    }

    guard coordinator.waitUntilReady(timeout: 10) else {
        try? coordinator.finish(stopping: [stream])
        throw RecorderError(message: "启动后 10 秒内没有收到视频帧，请检查屏幕录制权限")
    }
    if let failure = coordinator.failureMessage() {
        try? coordinator.finish(stopping: [stream])
        throw RecorderError(message: failure)
    }

    var audioStream: SCStream?
    if arguments.includeSystemAudio || arguments.includeMicrophone {
        guard let display = content.displays.first else {
            try? coordinator.finish(stopping: [stream])
            throw RecorderError(message: "找不到可用于录制音频的显示器")
        }
        let audioFilter = SCContentFilter(display: display, excludingApplications: [], exceptingWindows: [])
        let audioConfiguration = SCStreamConfiguration()
        audioConfiguration.width = 2
        audioConfiguration.height = 2
        audioConfiguration.capturesAudio = arguments.includeSystemAudio
        if arguments.includeMicrophone {
            guard #available(macOS 15.0, *) else {
                try? coordinator.finish(stopping: [stream])
                throw RecorderError(message: "麦克风录制需要 macOS 15 或更高版本")
            }
            audioConfiguration.captureMicrophone = true
        }
        let captureQueue = DispatchQueue(label: "com.appsnapshot.snapshot-recorder.audio")
        let configuredAudioStream = SCStream(filter: audioFilter, configuration: audioConfiguration, delegate: coordinator)
        do {
            if arguments.includeSystemAudio {
                try configuredAudioStream.addStreamOutput(coordinator, type: .audio, sampleHandlerQueue: captureQueue)
            }
            if arguments.includeMicrophone {
                if #available(macOS 15.0, *) {
                    try configuredAudioStream.addStreamOutput(coordinator, type: .microphone, sampleHandlerQueue: captureQueue)
                }
            }
            try await configuredAudioStream.startCapture()
            audioStream = configuredAudioStream
        } catch {
            try? coordinator.finish(stopping: [stream])
            throw RecorderError(message: "启动音频录制失败：\(error.localizedDescription)")
        }
    }

    emit("READY \(width) \(height)")
    DispatchQueue.global(qos: .userInitiated).async {
        while let line = readLine() {
            if line.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == "q" {
                break
            }
        }
        coordinator.requestStop()
    }

    coordinator.waitUntilStopRequested()
    if coordinator.failureMessage() != nil { emit("INTERRUPTED") }
    emit("FINALIZING")
    try coordinator.finish(stopping: [stream, audioStream].compactMap { $0 })
    emit("FINISHED")
}

@main
struct SnapshotRecorder {
    @MainActor
    static func main() async {
        if CommandLine.arguments.dropFirst().first == "--probe" {
            emit("ScreenCaptureKit")
            return
        }

        do {
            if CommandLine.arguments.count == 3, CommandLine.arguments[1] == "--recognize" {
                let text = try recognizeText(at: CommandLine.arguments[2])
                FileHandle.standardOutput.write(Data(text.utf8))
                return
            }
            // ScreenCaptureKit 最终会进入 WindowServer/CGS。普通命令行进程不会像 .app
            // 那样自动初始化 AppKit；未初始化就枚举窗口会触发 CGS_REQUIRE_INIT。
            let application = NSApplication.shared
            application.setActivationPolicy(.prohibited)
            application.finishLaunching()

            if CommandLine.arguments.dropFirst().first == "--list-windows" {
                guard CommandLine.arguments.count == 2 else {
                    throw RecorderError(message: "--list-windows 不接受其它参数")
                }
                try await runWindowList()
            } else if CommandLine.arguments.contains("--screenshot") {
                try await runScreenshot(arguments: ScreenshotArguments.parse(CommandLine.arguments))
            } else {
                let arguments = try Arguments.parse(CommandLine.arguments)
                // If Snapshot dies, stdin reaches EOF. The now-unread FINALIZING
                // pipe must not kill this process before finishWriting completes.
                signal(SIGPIPE, SIG_IGN)
                try await runRecording(arguments: arguments)
            }
        } catch {
            let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            emit("ERROR \(message)")
            emitError(message)
            exit(1)
        }
    }
}

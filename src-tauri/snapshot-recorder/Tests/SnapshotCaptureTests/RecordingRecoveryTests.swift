import AVFoundation
import ScreenCaptureKit
import XCTest
@testable import snapshot_recorder

final class RecordingRecoveryTests: XCTestCase {
    // Feed a synthetic frame through the same path used by ScreenCaptureKit.
    // This needs neither a window nor permission to capture the user's screen.
    private func frame(_ index: Int64 = 0, value: Int32 = 0) throws -> CMSampleBuffer {
        var pixel: CVPixelBuffer?
        XCTAssertEqual(CVPixelBufferCreate(nil, 320, 180, kCVPixelFormatType_32BGRA, nil, &pixel), kCVReturnSuccess)
        let image = try XCTUnwrap(pixel)
        CVPixelBufferLockBaseAddress(image, [])
        memset(CVPixelBufferGetBaseAddress(image), value, CVPixelBufferGetDataSize(image))
        CVPixelBufferUnlockBaseAddress(image, [])
        var format: CMVideoFormatDescription?
        XCTAssertEqual(CMVideoFormatDescriptionCreateForImageBuffer(allocator: nil, imageBuffer: image, formatDescriptionOut: &format), noErr)
        var sample: CMSampleBuffer?
        var timing = CMSampleTimingInfo(duration: CMTime(value: 1, timescale: 30), presentationTimeStamp: CMTime(value: index, timescale: 30), decodeTimeStamp: .invalid)
        XCTAssertEqual(CMSampleBufferCreateReadyWithImageBuffer(
            allocator: nil, imageBuffer: image, formatDescription: try XCTUnwrap(format),
            sampleTiming: &timing, sampleBufferOut: &sample
        ), noErr)
        return try XCTUnwrap(sample)
    }

    private func startedRecorder(at url: URL, rejectFirst: Bool = false) throws -> RecordingCoordinator {
        let recorder = RecordingCoordinator(
            outputURL: url, width: 320, height: 180, includeSystemAudio: false, includeMicrophone: false
        )
        if rejectFirst { recorder.hardware?.invalidate() }
        recorder.append(try frame(), of: .screen)
        XCTAssertTrue(recorder.waitUntilReady(timeout: 1))
        return recorder
    }

    func testHandoffFrameOwnsItsPixelsAndPreservesTiming() throws {
        for noisy in [false, true] {
            let sample = try frame(42, value: 173)
            let image = try XCTUnwrap(sample.imageBuffer)
            XCTAssertEqual(CVPixelBufferLockBaseAddress(image, []), noErr)
            let bytes = try XCTUnwrap(CVPixelBufferGetBaseAddress(image))
            let size = CVPixelBufferGetBytesPerRow(image) * CVPixelBufferGetHeight(image)
            if noisy { arc4random_buf(bytes, size) }
            let original = Data(bytes: bytes, count: size)
            CVPixelBufferUnlockBaseAddress(image, [])
            let saved = try XCTUnwrap(SavedFrame(sample))
            // ScreenCaptureKit may immediately reuse the original surface.
            CVPixelBufferLockBaseAddress(image, [])
            memset(CVPixelBufferGetBaseAddress(image), 0, size)
            CVPixelBufferUnlockBaseAddress(image, [])

            let restored = try XCTUnwrap(saved.restore())
            XCTAssertEqual(restored.presentationTimeStamp, sample.presentationTimeStamp)
            XCTAssertEqual(restored.duration, sample.duration)
            let copy = try XCTUnwrap(restored.imageBuffer)
            XCTAssertNotNil(CVPixelBufferGetIOSurface(copy))
            XCTAssertEqual(CVPixelBufferLockBaseAddress(copy, .readOnly), noErr)
            defer { CVPixelBufferUnlockBaseAddress(copy, .readOnly) }
            let base = try XCTUnwrap(CVPixelBufferGetBaseAddress(copy))
            original.withUnsafeBytes { source in
                for y in 0..<CVPixelBufferGetHeight(image) {
                    let src = source.baseAddress! + y * CVPixelBufferGetBytesPerRow(image)
                    let dst = base + y * CVPixelBufferGetBytesPerRow(copy)
                    XCTAssertEqual(memcmp(src, dst, CVPixelBufferGetWidth(image) * 4), 0)
                }
            }
        }
    }

    func testStopDuringSoftwareStartDrainsBoundedFramesInTimeOrder() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let first = directory.appendingPathComponent("first.mp4")
        let second = directory.appendingPathComponent("second.mp4")
        let format = MovieFormat(width: 320, height: 180, systemAudio: false, microphone: false)
        let previous = try MovieWriter(url: first, format: format, compressed: nil, start: .zero)
        try previous.appendVideo(frame())
        let opening = SoftwareStart(previous: previous, url: second, format: format,
                                    frames: [(HardwareH264.Frame(try frame(30)), [])])
        // Deliver two seconds of samples before consuming the startup result.
        for index in 31...90 {
            XCTAssertTrue(try opening.buffer(frame(Int64(index), value: Int32(index))))
        }
        let writer = try XCTUnwrap(opening.take(wait: true))
        writer.close(at: CMTime(value: 91, timescale: 30))
        try previous.waitForClose(until: .now() + 5)
        try writer.waitForClose(until: .now() + 5)
        let asset = AVURLAsset(url: second)
        let tracks = try await asset.loadTracks(withMediaType: .video)
        let reader = try AVAssetReader(asset: asset)
        let output = AVAssetReaderTrackOutput(track: try XCTUnwrap(tracks.first), outputSettings: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
        ])
        reader.add(output)
        XCTAssertTrue(reader.startReading())
        var times: [Double] = []
        while let sample = output.copyNextSampleBuffer() {
            XCTAssertNotNil(sample.imageBuffer)
            times.append(sample.presentationTimeStamp.seconds)
        }
        XCTAssertEqual(reader.status, .completed)
        XCTAssertLessThanOrEqual(times.count, 21)
        XCTAssertEqual(try XCTUnwrap(times.first), 0, accuracy: 0.002)
        XCTAssertEqual(try XCTUnwrap(times.last), 2, accuracy: 0.002)
        for (a, b) in zip(times, times.dropFirst()) {
            XCTAssertGreaterThan(b, a)
            XCTAssertLessThan(b - a, 0.25)
        }
    }

    func testUnavailableHardwareUsesSoftwareFromTheFirstFrame() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let recorder = try startedRecorder(at: url, rejectFirst: true)
        XCTAssertNil(recorder.hardware)
        try recorder.finish()
        let frame = try await AVAssetImageGenerator(asset: AVURLAsset(url: url)).image(at: .zero)
        XCTAssertEqual(frame.image.width, 320)
    }

    func testLostHardwarePreservesPreviousMovieAndRetriesTheRejectedFrame() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("recording.mp4")
        let recorder = try startedRecorder(at: url)
        guard let hardware = recorder.hardware else {
            try recorder.finish()
            throw XCTSkip("Hardware H.264 unavailable")
        }
        recorder.append(try frame(30), of: .screen)
        hardware.invalidate()
        recorder.append(try frame(60, value: 255), of: .screen)
        recorder.append(try frame(61), of: .screen)
        recorder.append(try frame(62, value: 255), of: .screen)
        XCTAssertNil(recorder.hardware)
        recorder.append(try frame(90), of: .screen)
        try recorder.finish()
        for (name, bright) in [("recording.mp4", false), ("recording.software.mp4", true)] {
            let asset = AVURLAsset(url: directory.appendingPathComponent(name))
            let duration = try await asset.load(.duration)
            XCTAssertGreaterThanOrEqual(duration.seconds, 1)
            let generator = AVAssetImageGenerator(asset: asset)
            generator.requestedTimeToleranceBefore = .zero
            generator.requestedTimeToleranceAfter = .zero
            let pixel = try XCTUnwrap(CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8,
                bytesPerRow: 4, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
            let expected: [Bool] = bright ? [true, false, true] : [false]
            for index in expected.indices {
                let time = CMTime(value: Int64(index), timescale: 30)
                let decoded = try await generator.image(at: time).image
                XCTAssertEqual(decoded.width, 320)
                pixel.draw(decoded, in: CGRect(x: 0, y: 0, width: 1, height: 1))
                let luma = try XCTUnwrap(pixel.data).load(as: UInt8.self)
                XCTAssertTrue(expected[index] ? luma > 235 : luma < 20, "\(name) frame \(index) was \(luma)")
            }
        }
    }

    func testStopDrainsAcceptedFramesAndIgnoresLateCaptureCallbacks() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let recorder = try startedRecorder(at: directory.appendingPathComponent("recording.mp4"))
        guard let hardware = recorder.hardware else {
            try recorder.finish()
            throw XCTSkip("Hardware H.264 unavailable")
        }
        hardware.invalidate()
        recorder.append(try frame(30, value: 255), of: .screen)
        recorder.append(try frame(31), of: .screen)
        recorder.requestStop()
        recorder.append(try frame(900), of: .screen)
        try recorder.finish()
        let first = AVURLAsset(url: directory.appendingPathComponent("recording.mp4"))
        let second = AVURLAsset(url: directory.appendingPathComponent("recording.software.mp4"))
        let firstDuration = try await first.load(.duration)
        let secondDuration = try await second.load(.duration)
        XCTAssertEqual(firstDuration.seconds, 1, accuracy: 0.01)
        XCTAssertGreaterThanOrEqual(secondDuration.seconds, 2.0 / 30 - 0.001)
        XCTAssertLessThan(secondDuration.seconds, 1)
        let generator = AVAssetImageGenerator(asset: second)
        generator.requestedTimeToleranceBefore = .zero
        generator.requestedTimeToleranceAfter = .zero
        _ = try await generator.image(at: CMTime(value: 1, timescale: 30))
    }

    func testRejectedOptionalStillDoesNotCreateAnEmptySecondFile() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("recording.mp4")
        let recorder = try startedRecorder(at: url)
        recorder.hardware?.invalidate()
        recorder.requestStop()
        try recorder.finish()
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: directory.path), ["recording.mp4"])
        let image = try await AVAssetImageGenerator(asset: AVURLAsset(url: url)).image(at: .zero)
        XCTAssertEqual(image.image.width, 320)
    }

    @available(macOS 15.0, *)
    func testBothAudioTracksSurviveTheHardwareSwitch() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let recorder = RecordingCoordinator(
            outputURL: directory.appendingPathComponent("recording.mp4"),
            width: 320, height: 180, includeSystemAudio: true, includeMicrophone: true
        )
        let format = try XCTUnwrap(AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48_000,
                                                channels: 2, interleaved: true))
        // Each video frame spans 1,600 stereo samples. Feed both inputs from
        // memory so the test never opens a physical capture device.
        let pcm = try CMBlockBuffer(length: 1600 * 4)
        try pcm.fillDataBytes(with: 0)
        for index in 0..<60 {
            if index == 30 { recorder.hardware?.invalidate() }
            recorder.append(try frame(Int64(index)), of: .screen)
            if index == 0, recorder.hardware == nil {
                try recorder.finish()
                throw XCTSkip("Hardware H.264 unavailable")
            }
            for source in [SCStreamOutputType.audio, .microphone] {
                var sample: CMSampleBuffer?
                XCTAssertEqual(CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                    allocator: nil, dataBuffer: pcm, formatDescription: format.formatDescription,
                    sampleCount: 1600, presentationTimeStamp: CMTime(value: Int64(index), timescale: 30),
                    packetDescriptions: nil, sampleBufferOut: &sample
                ), noErr)
                recorder.append(try XCTUnwrap(sample), of: source)
            }
            try await Task.sleep(nanoseconds: 8_000_000)
        }
        try recorder.finish()
        for name in ["recording.mp4", "recording.software.mp4"] {
            let asset = AVURLAsset(url: directory.appendingPathComponent(name))
            let tracks = try await asset.loadTracks(withMediaType: .audio)
            XCTAssertEqual(tracks.count, 2)
            for track in tracks {
                let range = try await track.load(.timeRange)
                XCTAssertLessThan(abs(range.start.seconds), 0.05)
                XCTAssertEqual(range.duration.seconds, 1, accuracy: 0.08)
            }
        }
    }

    func testSwitchCannotClobberAnExistingFileOrLoseThePriorMovie() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("recording.mp4")
        let other = directory.appendingPathComponent("recording.software.mp4")
        let recorder = try startedRecorder(at: url)
        guard let hardware = recorder.hardware else {
            try recorder.finish()
            throw XCTSkip("Hardware H.264 unavailable")
        }
        let original = Data("do not overwrite".utf8)
        try original.write(to: other)
        hardware.invalidate()
        recorder.append(try frame(30), of: .screen)
        XCTAssertThrowsError(try recorder.finish())
        XCTAssertEqual(try Data(contentsOf: other), original)
        let frame = try await AVAssetImageGenerator(asset: AVURLAsset(url: url)).image(at: .zero)
        XCTAssertEqual(frame.image.width, 320)
    }

    func testStaticWindowWritesFragmentsBeforeFinalization() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mp4")
        let interrupted = url.deletingPathExtension().appendingPathExtension("partial.mp4")
        defer {
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: interrupted)
        }
        let recorder = try startedRecorder(at: url)
        let start = DispatchTime.now().uptimeNanoseconds
        // A synthetic clock avoids waiting a minute or recording the screen.
        for second in 1...48 {
            recorder.checkpoint(now: start + UInt64(second) * 1_000_000_000)
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        try FileManager.default.copyItem(at: url, to: interrupted)
        try recorder.finish()
        let asset = AVURLAsset(url: interrupted)
        let duration = try await asset.load(.duration)
        XCTAssertGreaterThan(duration.seconds, 10)
        let frame = try await AVAssetImageGenerator(asset: asset).image(at: CMTime(seconds: 5, preferredTimescale: 600))
        XCTAssertEqual(frame.image.width, 320)
    }

    func testCaptureFailureFinishesReadableVideoAndReportsOriginalError() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".mp4")
        defer { try? FileManager.default.removeItem(at: url) }
        let recorder = try startedRecorder(at: url)
        recorder.recordFailure("forced stream loss")
        XCTAssertThrowsError(try recorder.finish()) { error in
            XCTAssertEqual(error.localizedDescription, "forced stream loss")
        }
        let asset = AVURLAsset(url: url)
        let duration = try await asset.load(.duration)
        XCTAssertGreaterThan(duration.seconds, 0)
        let frame = try await AVAssetImageGenerator(asset: asset).image(at: .zero)
        XCTAssertEqual(frame.image.width, 320)
    }
}

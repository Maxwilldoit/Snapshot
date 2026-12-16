import AVFoundation
import ScreenCaptureKit
import XCTest
@testable import snapshot_recorder

final class RecordingRecoveryTests: XCTestCase {
    // Feed a synthetic frame through the same path used by ScreenCaptureKit.
    // This needs neither a window nor permission to capture the user's screen.
    private func startedRecorder(at url: URL) throws -> RecordingCoordinator {
        let recorder = try RecordingCoordinator(
            outputURL: url, width: 320, height: 180, includeSystemAudio: false, includeMicrophone: false
        )
        var pixel: CVPixelBuffer?
        XCTAssertEqual(CVPixelBufferCreate(nil, 320, 180, kCVPixelFormatType_32BGRA, nil, &pixel), kCVReturnSuccess)
        let image = try XCTUnwrap(pixel)
        CVPixelBufferLockBaseAddress(image, [])
        memset(CVPixelBufferGetBaseAddress(image), 0, CVPixelBufferGetDataSize(image))
        CVPixelBufferUnlockBaseAddress(image, [])
        var format: CMVideoFormatDescription?
        XCTAssertEqual(CMVideoFormatDescriptionCreateForImageBuffer(allocator: nil, imageBuffer: image, formatDescriptionOut: &format), noErr)
        var sample: CMSampleBuffer?
        var timing = CMSampleTimingInfo(duration: CMTime(value: 1, timescale: 30), presentationTimeStamp: .zero, decodeTimeStamp: .invalid)
        XCTAssertEqual(CMSampleBufferCreateReadyWithImageBuffer(
            allocator: nil, imageBuffer: image, formatDescription: try XCTUnwrap(format),
            sampleTiming: &timing, sampleBufferOut: &sample
        ), noErr)
        recorder.append(try XCTUnwrap(sample), of: .screen)
        XCTAssertTrue(recorder.waitUntilReady(timeout: 1))
        return recorder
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

import AVFoundation
import Compression

// Open the continuation and warm up the software encoder off the capture
// queue. Only the coordinator consumes the result, including during stop.
final class SoftwareStart {
    typealias Audio = (sample: CMSampleBuffer, microphone: Bool)
    private let ready = DispatchSemaphore(value: 0)
    private let deadline = DispatchTime.now() + 10
    private var result: Result<MovieWriter, Error>?
    // The coordinator owns the incoming batch. The worker receives an
    // immutable batch and returns exclusive writer ownership via ready.
    private var buffered: [SavedFrame] = []
    private static let byteLimit = 96 << 20
    private var capacity = 20
    var audio: [Audio] = []

    init(previous: MovieWriter, url: URL, format: MovieFormat, frames: [(frame: HardwareH264.Frame, audio: [Audio])]) {
        run {
            let time = frames[0].frame.sample.presentationTimeStamp
            previous.close(at: time)
            let writer = try MovieWriter(url: url, format: format, compressed: nil, start: time)
            return try Self.write(to: writer) {
                for item in frames {
                    try writer.appendVideo(item.frame.sample)
                    for a in item.audio {
                        try writer.appendAudio(a.sample, microphone: a.microphone, buffered: true)
                    }
                }
            }
        }
    }

    private static func write(to writer: MovieWriter, _ body: () throws -> Void) throws -> MovieWriter {
        do {
            try body()
            return writer
        } catch {
            // A memory or input error need not make earlier packets unusable.
            writer.close(at: .invalid)
            try? writer.waitForClose(until: .now() + 3)
            throw error
        }
    }

    private func run(_ action: @escaping () throws -> MovieWriter) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            result = Result(catching: action)
            ready.signal()
        }
    }

    func buffer(_ sample: CMSampleBuffer) -> Bool {
        guard let image = sample.imageBuffer, CVPixelBufferGetDataSize(image) <= Self.byteLimit,
              let frame = SavedFrame(sample) else { return false }
        buffered.append(frame)
        var size = buffered.reduce(0) { $0 + $1.data.length }
        func span(_ index: Int) -> CMTime { buffered[index + 1].time - buffered[index - 1].time }
        // When overloaded, retain the endpoints and spread the remaining
        // samples across time. Never thin the audio or change timestamps.
        while buffered.count > capacity || size > Self.byteLimit {
            guard buffered.count > 2,
                  let index = (1..<(buffered.count - 1)).min(by: { span($0) < span($1) }) else {
                buffered.removeLast()
                return false
            }
            size -= buffered.remove(at: index).data.length
        }
        return true
    }

    func take(wait: Bool) throws -> MovieWriter? {
        let until = wait ? deadline : min(.now(), deadline)
        guard ready.wait(timeout: until) == .success, let result else {
            if until < deadline { return nil }
            throw RecorderError(message: "软件编码不可用")
        }
        let writer = try result.get()
        let frames = buffered
        let samples = audio
        audio.removeAll()
        buffered.removeAll()
        func flush() throws -> MovieWriter {
            try Self.write(to: writer) {
                var remaining = samples[...]
                for frame in frames {
                    while let a = remaining.first, a.sample.presentationTimeStamp < frame.time {
                        try writer.appendAudio(a.sample, microphone: a.microphone, buffered: true)
                        remaining.removeFirst()
                    }
                    guard let sample = autoreleasepool(invoking: frame.restore) else {
                        throw RecorderError(message: "写入视频帧失败：\(writer.errorMessage)")
                    }
                    try writer.appendVideo(sample)
                }
                for a in remaining {
                    try writer.appendAudio(a.sample, microphone: a.microphone, buffered: true)
                }
            }
        }
        if wait || frames.count <= 2 { return try flush() }
        // Bound the catch-up period even when the software encoder can
        // only just sustain the source rate. No buffer exists in steady state.
        capacity = max(2, frames.count / 2)
        run(flush)
        return nil
    }
}

// Detach from ScreenCaptureKit's fixed-size surface pool during a cold start.
// This is lossless temporary storage, never an extra video encoding pass.
struct SavedFrame {
    private let format: CMFormatDescription
    private let attachments: CFDictionary?
    private let stride: Int
    private let width: Int
    private let height: Int
    private let duration: CMTime
    let time: CMTime
    fileprivate let data: NSData

    init?(_ sample: CMSampleBuffer) {
        guard let image = sample.imageBuffer, let format = sample.formatDescription,
              CVPixelBufferGetPixelFormatType(image) == kCVPixelFormatType_32BGRA,
              CVPixelBufferLockBaseAddress(image, .readOnly) == noErr else { return nil }
        defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
        guard let src = CVPixelBufferGetBaseAddress(image) else { return nil }
        self.format = format
        attachments = CVBufferCopyAttachments(image, .shouldPropagate)
        width = CVPixelBufferGetWidth(image)
        height = CVPixelBufferGetHeight(image)
        stride = CVPixelBufferGetBytesPerRow(image)
        duration = sample.duration
        time = sample.presentationTimeStamp
        let size = stride * height
        let buffer = UnsafeMutablePointer<UInt8>.allocate(capacity: size)
        defer { buffer.deallocate() }
        let count = compression_encode_buffer(buffer, size, src.assumingMemoryBound(to: UInt8.self), size, nil, COMPRESSION_LZ4)
        data = count > 0 && count < size ? NSData(bytes: buffer, length: count) : NSData(bytes: src, length: size)
    }

    func restore() -> CMSampleBuffer? {
        var copy: CVPixelBuffer?
        let attributes = [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary
        guard CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_32BGRA, attributes, &copy) == noErr,
              let copy, CVPixelBufferLockBaseAddress(copy, []) == noErr else { return nil }
        defer { CVPixelBufferUnlockBaseAddress(copy, []) }
        guard let dst = CVPixelBufferGetBaseAddress(copy) else { return nil }
        let dstStride = CVPixelBufferGetBytesPerRow(copy)
        let size = stride * height
        let temp = dstStride == stride ? nil : UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 64)
        defer { temp?.deallocate() }
        let target = temp ?? dst
        if data.length == size {
            memcpy(target, data.bytes, size)
        } else {
            guard compression_decode_buffer(target.assumingMemoryBound(to: UInt8.self), size,
                  data.bytes.assumingMemoryBound(to: UInt8.self), data.length, nil, COMPRESSION_LZ4) == size else { return nil }
        }
        if let temp {
            for y in 0..<height {
                memcpy(dst + y * dstStride, temp + y * stride, width * 4)
            }
        }
        if let attachments { CVBufferSetAttachments(copy, attachments, .shouldPropagate) }
        var timing = CMSampleTimingInfo(duration: duration, presentationTimeStamp: time, decodeTimeStamp: .invalid)
        var buffer: CMSampleBuffer?
        guard CMSampleBufferCreateReadyWithImageBuffer(allocator: nil, imageBuffer: copy, formatDescription: format,
              sampleTiming: &timing, sampleBufferOut: &buffer) == noErr else { return nil }
        return buffer
    }
}

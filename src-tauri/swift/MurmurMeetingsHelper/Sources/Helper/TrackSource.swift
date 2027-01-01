import FluidAudio
import Foundation

/// The samples of a track, read from its file when FluidAudio asks for them.
/// Given the file, FluidAudio maps all of it, and the pages it went through
/// stay in the memory of the helper: 330 MB for three hours, while a second
/// helper still hears the microphone. The samples are the same.
final class TrackSource: AudioSampleSource {
    private let file: Int32
    /// Where the samples start in the file, in bytes.
    private let start: Int
    let sampleCount: Int

    /// `nil` for anything but the 16-bit mono WAV Murmur records.
    init?(_ url: URL, sampleRate: Int) {
        let file = open(url.path, O_RDONLY)
        guard file >= 0 else { return nil }
        guard let samples = Self.samples(in: file, sampleRate: sampleRate) else {
            close(file)
            return nil
        }
        self.file = file
        start = samples.start
        sampleCount = samples.count
    }

    deinit {
        close(file)
    }

    func copySamples(
        into destination: UnsafeMutablePointer<Float>, offset: Int, count: Int
    ) throws {
        let first = max(0, offset)
        let available = min(sampleCount - first, count)
        guard available > 0 else { return }
        try withUnsafeTemporaryAllocation(of: Int16.self, capacity: available) { samples in
            guard
                Self.read(
                    file, at: start + first * 2, into: UnsafeMutableRawBufferPointer(samples))
            else { throw CocoaError(.fileReadUnknown) }
            for index in 0..<available {
                destination[index] = Float(Int16(littleEndian: samples[index])) / 32768
            }
        }
    }

    /// Where the samples of a WAV start and how many it holds.
    private static func samples(in file: Int32, sampleRate: Int) -> (start: Int, count: Int)? {
        func bytes(_ count: Int, at offset: Int) -> [UInt8]? {
            var bytes = [UInt8](repeating: 0, count: count)
            let whole = bytes.withUnsafeMutableBytes { read(file, at: offset, into: $0) }
            return whole ? bytes : nil
        }
        func number(_ bytes: ArraySlice<UInt8>) -> Int {
            bytes.reversed().reduce(0) { $0 << 8 | Int($1) }
        }
        let size = Int(lseek(file, 0, SEEK_END))
        guard let riff = bytes(12, at: 0), riff[..<4].elementsEqual("RIFF".utf8),
            riff[8...].elementsEqual("WAVE".utf8)
        else { return nil }
        var at = 12
        var readable = false
        while let head = bytes(8, at: at) {
            let length = number(head[4...])
            let body = at + 8
            if head[..<4].elementsEqual("fmt ".utf8) {
                guard let format = bytes(16, at: body) else { return nil }
                // PCM, one channel, the rate, 16 bits.
                readable =
                    number(format[..<2]) == 1 && number(format[2..<4]) == 1
                    && number(format[4..<8]) == sampleRate && number(format[14...]) == 16
            } else if head[..<4].elementsEqual("data".utf8) {
                return readable ? (body, min(length, size - body) / 2) : nil
            }
            at = body + length + length % 2
        }
        return nil
    }

    /// Fills `buffer` from the file. `false` when the file ends before.
    private static func read(
        _ file: Int32, at offset: Int, into buffer: UnsafeMutableRawBufferPointer
    ) -> Bool {
        var done = 0
        while done < buffer.count {
            let count = pread(
                file, buffer.baseAddress! + done, buffer.count - done, off_t(offset + done))
            if count < 0 && errno == EINTR { continue }
            guard count > 0 else { return false }
            done += count
        }
        return true
    }
}

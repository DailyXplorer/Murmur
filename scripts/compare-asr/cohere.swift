// Compiled in a disposable copy of the helper package, using the same lockfile.
// Keep the pipe protocol compatible with the shipping helper's serve mode.
import FluidAudio
import Foundation

struct Request: Decodable {
    let id: Int
    let wav: String
    let language: String?
    let clean: Bool
}

struct Timing: Encodable {
    let w: String
    let s: Double
    let e: Double
}

struct Reply: Encodable {
    let id: Int
    let text: String
    let words: [Timing]
}

let dir = URL(fileURLWithPath: CommandLine.arguments[1])
let variant: CohereAsrConfig.Model = CommandLine.arguments[2] == "nano" ? .transcribe2Nano : .transcribe2
ModelHub.offlineMode = true
let models = try await CoherePipeline.loadModels(
    encoderDir: dir, decoderDir: dir, vocabDir: dir, model: variant)
guard models.alignment != nil else { fatalError("Missing timestamp model") }
let pipeline = CoherePipeline()
print(#"{"type":"ready"}"#)
fflush(nil)
while let line = readLine() {
    let request = try JSONDecoder().decode(Request.self, from: Data(line.utf8))
    let pcm = try AudioConverter().resampleAudioFile(URL(fileURLWithPath: request.wav))
    let result = try await pipeline.transcribe(
        audio: pcm, models: models,
        language: request.language.flatMap(CohereAsrConfig.Language.init(rawValue:)),
        transcriptMode: request.clean ? .clean : .verbatim)
    guard result.cappedWindows == 0 else { fatalError("Truncated run") }
    let reply = Reply(
        id: request.id, text: result.text,
        words: (result.wordTimings ?? []).map { Timing(w: $0.word, s: $0.startTime, e: $0.endTime) })
    print(String(decoding: try JSONEncoder().encode(reply), as: UTF8.self))
    fflush(nil)
}

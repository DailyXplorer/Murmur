// tap-rate-probe: runs Murmur's own system audio tap while the output device
// changes its sample rate, as a Bluetooth headset does when a call opens its
// microphone. Not shipped.
//
// The tap names a rate with every buffer, and Rust places the frames by it.
// Frames divided by their rate must therefore make one second of audio per
// second of clock, at every rate and from a start at any of them. The probe
// exits with 1 when a measure is more than 5 % off.
//
// It changes the rate of the default output and puts it back at the end. Use
// a virtual device such as BlackHole as the output, play something during the
// run, and allow System Audio Recording for the terminal.
//
// Build: swiftc -target arm64-apple-macos14.4 scripts/tap-rate-probe/main.swift \
//          src-tauri/swift/meeting_audio.swift -o /tmp/tap-rate-probe
// Run:   /tmp/tap-rate-probe [--from RATE] RATE...
//        /tmp/tap-rate-probe --stall, then `sudo killall coreaudiod` once it
//        says so: the tap must come back on its own.
// `--calls` first records only the processes there are, as with call audio
// only, instead of everything the Mac plays.

import CoreAudio
import Foundation

setbuf(stdout, nil)

var rateAddress = AudioObjectPropertyAddress(
    mSelector: kAudioDevicePropertyNominalSampleRate,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain)

func defaultOutput() -> AudioObjectID {
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)
    var device = AudioObjectID(kAudioObjectUnknown)
    var size = UInt32(MemoryLayout<AudioObjectID>.size)
    AudioObjectGetPropertyData(
        AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device)
    return device
}

func rate() -> Double {
    var value = Float64(0)
    var size = UInt32(MemoryLayout<Float64>.size)
    AudioObjectGetPropertyData(defaultOutput(), &rateAddress, 0, nil, &size, &value)
    return value
}

func setRate(_ rate: Double) {
    var value = rate
    let status = AudioObjectSetPropertyData(
        defaultOutput(), &rateAddress, 0, nil, UInt32(MemoryLayout<Float64>.size), &value)
    if status != noErr { print("cannot set \(Int(rate)) Hz: \(status)") }
    Thread.sleep(forTimeInterval: 2)
}

let lock = NSLock()
/// Frames heard since the last measure began, by the rate they came with.
var heard: [Double: Int] = [:]
var wrong = 0

func measure(_ label: String) {
    lock.lock(); heard = [:]; lock.unlock()
    let start = Date()
    Thread.sleep(forTimeInterval: 3)
    let elapsed = Date().timeIntervalSince(start)
    lock.lock(); let frames = heard; lock.unlock()
    let audio = frames.reduce(0) { $0 + Double($1.value) / $1.key } / elapsed
    if abs(audio - 1) > 0.05 { wrong += 1 }
    let named = frames.map { "\($0.value) frames named \(Int($0.key)) Hz" }.joined(separator: ", ")
    print(String(
        format: "%@: output at %.0f Hz, %@, %.2f s of audio per second",
        label, rate(), named, audio))
}

let original = rate()
var arguments = Array(CommandLine.arguments.dropFirst())
let calls = arguments.first == "--calls"
if calls { arguments.removeFirst() }
if arguments.first == "--from", arguments.count > 1, let from = Double(arguments[1]) {
    setRate(from)
    arguments.removeFirst(2)
}
let status = murmurSystemTapStart(
    nil,
    { _, _, frames, rate in
        lock.lock(); heard[rate, default: 0] += Int(frames); lock.unlock()
    }, calls ? { _, _ in true } : nil)
guard status == 0 else {
    print("the tap did not start: \(status)")
    setRate(original)
    exit(2)
}
Thread.sleep(forTimeInterval: 1)
measure("start")
if arguments.first == "--stall" {
    print("restart coreaudiod now")
    var gap = false
    // Short looks: the tap can be back within half a second.
    for _ in 0..<200 {
        lock.lock(); heard = [:]; lock.unlock()
        Thread.sleep(forTimeInterval: 0.1)
        lock.lock(); gap = gap || heard.isEmpty; lock.unlock()
    }
    if !gap { print("the audio never stopped, so nothing was tested"); wrong += 1 }
    measure("after the restart")
}
for next in arguments.compactMap(Double.init) {
    setRate(next)
    measure("changed")
}
_ = murmurSystemTapStop()
setRate(original)
print(wrong == 0 ? "RESULT ok" : "RESULT \(wrong) wrong")
exit(wrong == 0 ? 0 : 1)

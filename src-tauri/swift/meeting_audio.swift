// C ABI over a Core Audio process tap, for the system audio track of a
// meeting. Status codes are mirrored in src/meetings/capture/system.rs.
//
// The flow follows Apple's "Capturing system audio with Core Audio taps" and
// the open-source AudioCap app: a global tap of every process but Murmur, a
// private aggregate device that carries it, and an IOProc on that device.
// Process taps need macOS 14.4; every use sits behind `#available`, so the
// symbols are weak and the app still launches on older macOS.

import CoreAudio
import Foundation

private let ok: Int32 = 0
private let osTooOld: Int32 = 1
private let alreadyRunning: Int32 = 2
private let tapFailed: Int32 = 3
private let aggregateFailed: Int32 = 4
private let formatUnsupported: Int32 = 5
private let deviceFailed: Int32 = 6

public typealias MurmurSelectCallback =
    @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<CChar>?) -> Bool

public typealias MurmurSamplesCallback =
    @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<Float>?, Int32, Double) -> Void

@_cdecl("murmur_system_audio_support")
public func murmurSystemAudioSupport() -> Int32 {
    if #available(macOS 14.4, *) { return ok }
    return osTooOld
}

/// The on-device analysis helper (FluidAudio) needs macOS 15: on macOS 14 its
/// speaker diarizer crashes in BNNS on every run (FluidAudio issue #878).
@_cdecl("murmur_meeting_analysis_support")
public func murmurMeetingAnalysisSupport() -> Int32 {
    if #available(macOS 15.0, *) { return ok }
    return osTooOld
}

private let sessionLock = NSLock()
private var session: AnyObject?

/// Starts tapping system audio and calls `onSamples` with mono Float32 frames
/// from a private queue until `murmur_system_tap_stop` returns.
@_cdecl("murmur_system_tap_start")
public func murmurSystemTapStart(
    _ context: UnsafeMutableRawPointer?,
    _ onSamples: MurmurSamplesCallback,
    _ select: MurmurSelectCallback?
) -> Int32 {
    guard #available(macOS 14.4, *) else { return osTooOld }
    sessionLock.lock()
    defer { sessionLock.unlock() }
    if session != nil { return alreadyRunning }
    let tap = SystemTap(context: context, callback: onSamples, select: select)
    let status = tap.start()
    if status == ok { session = tap }
    return status
}

/// Stops the tap. No callback runs once this returns. Returns 1 when another
/// app played sound while the tap ran: a tap that gave only zeros then was
/// denied the audio, not left without any.
@_cdecl("murmur_system_tap_stop")
public func murmurSystemTapStop() -> Int32 {
    guard #available(macOS 14.4, *) else { return 0 }
    sessionLock.lock()
    let tap = session as? SystemTap
    session = nil
    sessionLock.unlock()
    return tap?.stop() == true ? 1 : 0
}

/// Mutes (1) or unmutes (0) what the tap hears on the speakers while the tap
/// keeps capturing it. Muted only while the tap is read, so the sound comes
/// back as soon as the tap stops, and with the process if Murmur quits or
/// crashes: the tap is private to it. Returns 0 on success, 1 when no tap
/// runs, and the Core Audio status otherwise.
@_cdecl("murmur_system_tap_set_muted")
public func murmurSystemTapSetMuted(_ muted: Int32) -> Int32 {
    guard #available(macOS 14.4, *) else { return 1 }
    sessionLock.lock()
    let tap = session as? SystemTap
    sessionLock.unlock()
    guard let tap else { return 1 }
    return tap.setMuted(muted != 0)
}

/// 1 while the system audio device has been down for a few seconds after an
/// output change, despite the retries; the recording then holds silence.
@_cdecl("murmur_system_tap_interrupted")
public func murmurSystemTapInterrupted() -> Int32 {
    guard #available(macOS 14.4, *) else { return 0 }
    sessionLock.lock()
    let tap = session as? SystemTap
    sessionLock.unlock()
    return tap?.interrupted() == true ? 1 : 0
}

/// Whether System Audio Recording is allowed: 0 yes, 1 denied, 2 not asked
/// yet or unknown.
@_cdecl("murmur_system_audio_permission")
public func murmurSystemAudioPermission() -> Int32 {
    audioCapturePermission()
}

/// Where the Mac plays sound, for the echo filter: the default output's
/// transport type, its data source on the output side (0 when it has none),
/// and 1 in `hasInput` when it also has input streams, as a headset does.
/// Returns 1 when there is no default output. The device's name is not read:
/// it can hold the owner's name.
@_cdecl("murmur_output_route")
public func murmurOutputRoute(
    _ transport: UnsafeMutablePointer<UInt32>,
    _ dataSource: UnsafeMutablePointer<UInt32>,
    _ hasInput: UnsafeMutablePointer<Int32>
) -> Int32 {
    guard let device = defaultOutputDevice() else { return 1 }
    transport.pointee = property(device, kAudioDevicePropertyTransportType, as: UInt32.self) ?? 0
    dataSource.pointee = property(
        device, kAudioDevicePropertyDataSource, scope: kAudioObjectPropertyScopeOutput,
        as: UInt32.self) ?? 0
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyStreams,
        mScope: kAudioObjectPropertyScopeInput,
        mElement: kAudioObjectPropertyElementMain)
    var size: UInt32 = 0
    let inputs = AudioObjectGetPropertyDataSize(device, &address, 0, nil, &size) == noErr && size > 0
    hasInput.pointee = inputs ? 1 : 0
    return ok
}

/// The processes other than Murmur whose audio input runs now, for call
/// detection: one "pid<TAB>bundle id" line each, written into `buffer` with
/// a closing NUL when it fits. Returns the length of the whole list, or -1
/// before macOS 14, whose Core Audio does not tell.
@_cdecl("murmur_mic_users")
public func murmurMicUsers(_ buffer: UnsafeMutablePointer<CChar>?, _ capacity: Int32) -> Int32 {
    guard #available(macOS 14.0, *) else { return -1 }
    let own = getpid()
    let list = processObjects().compactMap { object -> String? in
        guard property(object, kAudioProcessPropertyIsRunningInput, as: UInt32.self) == 1,
              let pid = property(object, kAudioProcessPropertyPID, as: pid_t.self), pid != own
        else { return nil }
        return "\(pid)\t\(processBundleID(object) ?? "")\n"
    }.joined()
    return writeList(list, buffer, capacity)
}

/// The input devices the processes other than Murmur read from now, for the
/// meeting's microphone track to follow the call app: one
/// "pid<TAB>bundle id<TAB>device name" line per process and device, written
/// like `murmur_mic_users`' list. The name is the one cpal gives the device;
/// Core Audio's per-process list holds the device objects, and only their
/// name reaches Rust, which never logs it. Returns the length of the whole
/// list, or -1 before macOS 14.
@_cdecl("murmur_mic_user_inputs")
public func murmurMicUserInputs(_ buffer: UnsafeMutablePointer<CChar>?, _ capacity: Int32) -> Int32 {
    guard #available(macOS 14.0, *) else { return -1 }
    let own = getpid()
    let list = processObjects().flatMap { object -> [String] in
        guard property(object, kAudioProcessPropertyIsRunningInput, as: UInt32.self) == 1,
              let pid = property(object, kAudioProcessPropertyPID, as: pid_t.self), pid != own
        else { return [] }
        let bundleID = processBundleID(object) ?? ""
        return processInputDevices(object).compactMap { device -> String? in
            guard let name = deviceName(device) else { return nil }
            return "\(pid)\t\(bundleID)\t\(name)\n"
        }
    }.joined()
    return writeList(list, buffer, capacity)
}

/// Copies `list` and a closing NUL into `buffer` when they fit, and returns
/// the length of the list either way.
private func writeList(_ list: String, _ buffer: UnsafeMutablePointer<CChar>?, _ capacity: Int32)
    -> Int32
{
    let bytes = Array(list.utf8)
    if let buffer, bytes.count < Int(capacity) {
        bytes.withUnsafeBufferPointer { source in
            source.withMemoryRebound(to: CChar.self) { source in
                buffer.update(from: source.baseAddress!, count: bytes.count)
            }
        }
        buffer[bytes.count] = 0
    }
    return Int32(clamping: bytes.count)
}

/// The input devices `object`, a process, reads from now (macOS 14).
@available(macOS 14.0, *)
private func processInputDevices(_ object: AudioObjectID) -> [AudioObjectID] {
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioProcessPropertyDevices,
        mScope: kAudioObjectPropertyScopeInput,
        mElement: kAudioObjectPropertyElementMain)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(object, &address, 0, nil, &size) == noErr, size > 0
    else { return [] }
    var devices = [AudioObjectID](
        repeating: AudioObjectID(kAudioObjectUnknown),
        count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &devices) == noErr
    else { return [] }
    return Array(devices.prefix(Int(size) / MemoryLayout<AudioObjectID>.size))
        .filter { $0 != kAudioObjectUnknown }
}

/// A device's name as cpal reads it, with no tab or line break so that it
/// fits a line of the list.
private func deviceName(_ device: AudioObjectID) -> String? {
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyDeviceNameCFString,
        mScope: kAudioObjectPropertyScopeOutput,
        mElement: kAudioObjectPropertyElementMain)
    var name: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, &name) == noErr,
          let name
    else { return nil }
    let text = name.takeRetainedValue() as String
    return text.isEmpty ? nil : String(text.map { "\t\n\r".contains($0) ? " " : $0 })
}

/// Every process Core Audio knows of (macOS 14).
@available(macOS 14.0, *)
private func processObjects() -> [AudioObjectID] {
    var address = processListAddress
    let system = AudioObjectID(kAudioObjectSystemObject)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(system, &address, 0, nil, &size) == noErr, size > 0
    else { return [] }
    var objects = [AudioObjectID](
        repeating: AudioObjectID(kAudioObjectUnknown),
        count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(system, &address, 0, nil, &size, &objects) == noErr
    else { return [] }
    return Array(objects.prefix(Int(size) / MemoryLayout<AudioObjectID>.size))
}

@available(macOS 14.0, *)
private func processBundleID(_ object: AudioObjectID) -> String? {
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioProcessPropertyBundleID,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)
    var bundleID: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &bundleID) == noErr,
          let bundleID
    else { return nil }
    return bundleID.takeRetainedValue() as String
}

/// Looks, one a second, without a buffer before a rebuild.
private let shortestStall = 5

private let permissionGranted: Int32 = 0
private let permissionDenied: Int32 = 1
private let permissionUnknown: Int32 = 2

private typealias TCCPreflight = @convention(c) (CFString, CFDictionary?) -> Int32

/// TCC's own preflight, read the way AudioCap reads it: no public API
/// tells this permission.
private let tccPreflight: TCCPreflight? = {
    guard let tcc = dlopen(
        "/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC", RTLD_NOW),
        let symbol = dlsym(tcc, "TCCAccessPreflight")
    else { return nil }
    return unsafeBitCast(symbol, to: TCCPreflight.self)
}()

private func audioCapturePermission() -> Int32 {
    switch tccPreflight?("kTCCServiceAudioCapture" as CFString, nil) {
    case permissionGranted: return permissionGranted
    case permissionDenied: return permissionDenied
    default: return permissionUnknown
    }
}

@available(macOS 14.4, *)
private final class SystemTap: @unchecked Sendable {
    private let context: UnsafeMutableRawPointer?
    private let callback: MurmurSamplesCallback
    /// Runs the IOProc. Separate from `control`, so stopping the device from
    /// `control` never waits on itself.
    private let ioQueue = DispatchQueue(label: "murmur.meeting.system-audio.io", qos: .userInitiated)
    /// Serializes start, stop and output-device changes.
    private let control = DispatchQueue(label: "murmur.meeting.system-audio.control")

    private var tapID = AudioObjectID(kAudioObjectUnknown)
    private var tapUID = ""
    private var tapDescription: CATapDescription?
    /// Waits for Murmur's own audio object when the tap started without it.
    private var processListener: AudioObjectPropertyListenerBlock?
    private var aggregateID = AudioObjectID(kAudioObjectUnknown)
    private var procID: AudioDeviceIOProcID?
    private var rateListener: AudioObjectPropertyListenerBlock?
    /// The rate of the frames the IOProc gets. Only touched on `ioQueue`.
    private var frameRate: Double = 0
    /// Buffers the IOProc got. Only touched on `ioQueue`.
    private var buffersHeard = 0
    /// `buffersHeard` at the last look, the looks since then that found no new
    /// buffer while an app played, and how many of those call for a rebuild.
    private var lastHeard = 0
    private var stalledLooks = 0
    private var stallLimit = shortestStall
    private var outputListener: AudioObjectPropertyListenerBlock?
    private var playbackWatch: DispatchSourceTimer?
    /// Another process had its audio output running at some point.
    private var othersPlayed = false
    /// The tap was made before System Audio Recording was allowed. It keeps
    /// delivering zeros, so it is made again once the grant lands.
    private var awaitingPermission = false
    /// There is no tap to read: `rebuildTap` could not make one, or it ended.
    private var tapMissing = false
    private var stopped = false
    /// The speakers stay silent while the tap is read.
    private var muted = false
    /// When rebuilding the device after an output change first failed.
    private var downSince: Date?
    /// Output changes seen, so only the latest one's rebuild retries.
    private var rebuilds = 0
    private var mono: [Float] = []

    private var select: MurmurSelectCallback?
    private var included = Set<AudioObjectID>()

    init(context: UnsafeMutableRawPointer?, callback: MurmurSamplesCallback, select: MurmurSelectCallback?) {
        self.select = select
        self.context = context
        self.callback = callback
    }

    func start() -> Int32 {
        control.sync {
            var own = createTap()
            var status = own == nil ? tapFailed : startDevice()
            if status != ok, select != nil {
                // Starting with no usable process is the only time a scoped
                // recording widens. A quiet call later must stay quiet.
                NSLog("Murmur: call processes unavailable, recording all apps")
                stopDevice()
                destroyTap()
                select = nil
                included.removeAll()
                own = createTap()
                status = own == nil ? tapFailed : startDevice()
            }
            if status != ok {
                destroyTap()
                return status
            }
            watchProcesses(own ?? [])
            listenForOutputChanges()
            watchPlayback()
            return ok
        }
    }

    /// Creates the tap and returns the processes it leaves out, or nil.
    private func createTap() -> [AudioObjectID]? {
        let own = ownProcessObjects()
        let description: CATapDescription
        if select != nil {
            included = callProcesses()
            guard !included.isEmpty else { return nil }
            description = CATapDescription(stereoMixdownOfProcesses: Array(included))
        } else {
            description = CATapDescription(stereoGlobalTapButExcludeProcesses: own)
        }
        description.uuid = UUID()
        description.isPrivate = true
        description.muteBehavior = muted ? .mutedWhenTapped : .unmuted
        awaitingPermission = audioCapturePermission() != permissionGranted
        var tap = AudioObjectID(kAudioObjectUnknown)
        guard AudioHardwareCreateProcessTap(description, &tap) == noErr,
              tap != kAudioObjectUnknown
        else { return nil }
        tapID = tap
        tapUID = description.uuid.uuidString
        tapDescription = description
        return own
    }

    /// Makes the tap and its device again. Without a tap (no call process at
    /// this instant, or a refusal by Core Audio), nothing else would make one:
    /// `tapMissing` has the one-second watch try again until it works or the
    /// meeting stops.
    private func rebuildTap() {
        stopWatchingProcesses()
        stopDevice()
        destroyTap()
        // Core Audio's server forgets its listeners when it restarts.
        stopListeningForOutputChanges()
        listenForOutputChanges()
        guard let own = createTap() else {
            if !tapMissing { NSLog("Murmur: cannot rebuild the meeting tap yet") }
            tapMissing = true
            // Without a call process there is nothing to miss.
            let expected = select == nil || !included.isEmpty
            if expected, downSince == nil { downSince = Date() }
            return
        }
        tapMissing = false
        watchProcesses(own)
        rebuilds += 1
        rebuild(rebuilds, retryIn: 0.5)
    }

    private func callProcesses() -> Set<AudioObjectID> {
        guard let select else { return [] }
        _ = select(context, nil)
        var result = Set<AudioObjectID>()
        for object in processObjects() {
            guard let pid = property(object, kAudioProcessPropertyPID, as: pid_t.self),
                  pid != getpid(), let bundle = processBundleID(object),
                  bundle.withCString({ select(context, $0) })
            else { continue }
            // Translate again in case a helper exited during enumeration.
            if let current = processObject(pid), current == object { result.insert(object) }
        }
        return result
    }

    private func refreshCalls() {
        let next = callProcesses()
        guard next != included, let description = tapDescription else { return }
        description.processes = Array(next)
        if updateDescription(description) == noErr {
            included = next
        } else {
            description.processes = Array(included)
            NSLog("Murmur: cannot update the call audio tap")
            // The processes in `included` ended with the tap, so waiting for
            // them to play (`rebuildIfStalled`) would never make a new one.
            if tapEnded() { tapMissing = true }
        }
    }

    // Global taps wait for the first chime. Scoped taps keep listening for
    // replacement helpers and for new apps until Stop.
    private func watchProcesses(_ own: [AudioObjectID]) {
        guard select != nil || own.isEmpty else { return }
        let listener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            guard let self, !self.stopped, self.processListener != nil else { return }
            if self.select != nil { self.refreshCalls(); return }
            if self.excludeOwnProcess() { self.stopWatchingProcesses() }
        }
        var address = processListAddress
        if AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &address, control, listener) == noErr
        {
            processListener = listener
        }
        // It may have appeared between the first look and the listener.
        if select != nil { refreshCalls() }
        else if excludeOwnProcess() { stopWatchingProcesses() }
    }

    /// Returns whether Murmur's audio object is now out of the tap.
    private func excludeOwnProcess() -> Bool {
        let own = ownProcessObjects()
        guard !own.isEmpty, let description = tapDescription else { return false }
        description.processes = own
        let status = updateDescription(description)
        if status != noErr {
            NSLog("Murmur: cannot exclude its own sounds from the meeting tap (%d)", status)
        }
        // Retrying on every process change would not help.
        return true
    }

    /// Whether the tap is gone, as after Core Audio's server restarted.
    private func tapEnded() -> Bool { tapFormat() == nil }

    /// Mutes or unmutes the speakers while the tap keeps capturing. Without a
    /// tap the sound plays, and the next tap is made as asked here.
    func setMuted(_ on: Bool) -> Int32 {
        control.sync { () -> Int32 in
            guard !stopped else { return 1 }
            guard let description = tapDescription, !tapEnded() else {
                muted = on
                return ok
            }
            // The description is the tap's own object: a refused change must
            // not stay in it, or the next update would apply it unseen.
            let previous = description.muteBehavior
            description.muteBehavior = on ? .mutedWhenTapped : .unmuted
            let status = updateDescription(description)
            guard status == noErr else {
                description.muteBehavior = previous
                return Int32(status)
            }
            muted = on
            return ok
        }
    }

    private func updateDescription(_ description: CATapDescription) -> OSStatus {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioTapPropertyDescription,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var value = description
        return withUnsafeMutablePointer(to: &value) { pointer in
            AudioObjectSetPropertyData(
                tapID, &address, 0, nil, UInt32(MemoryLayout<CATapDescription>.size), pointer)
        }
    }

    private func stopWatchingProcesses() {
        guard let listener = processListener else { return }
        var address = processListAddress
        AudioObjectRemovePropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &address, control, listener)
        processListener = nil
    }

    /// Returns whether another process played sound while the tap ran.
    func stop() -> Bool {
        let played = control.sync {
            stopped = true
            playbackWatch?.cancel()
            playbackWatch = nil
            if !othersPlayed { othersPlayed = otherProcessPlaysOutput(select == nil ? nil : included) }
            stopListeningForOutputChanges()
            stopWatchingProcesses()
            stopDevice()
            destroyTap()
            return othersPlayed
        }
        // Let an IOProc call already queued finish before the caller frees
        // the context.
        ioQueue.sync {}
        return played
    }

    /// Checks every second whether another process plays sound, until one
    /// does. The process list is readable without the System Audio Recording
    /// permission, so it tells a denied tap from a Mac that played nothing.
    /// Meanwhile a tap made before the permission was allowed (the first
    /// meeting, whose start shows the prompt) is rebuilt once it is, and
    /// until Stop a device that went quiet on its own is started again.
    private func watchPlayback() {
        let timer = DispatchSource.makeTimerSource(queue: control)
        timer.schedule(deadline: .now(), repeating: .seconds(1), leeway: .milliseconds(250))
        timer.setEventHandler { [weak self] in
            guard let self, !self.stopped else { return }
            if self.select != nil { self.refreshCalls() }
            if !self.othersPlayed {
                self.othersPlayed = otherProcessPlaysOutput(self.select == nil ? nil : self.included)
            }
            if self.tapMissing {
                self.rebuildTap()
            } else if self.awaitingPermission, audioCapturePermission() == permissionGranted {
                NSLog("Murmur: System Audio Recording allowed, rebuilding the meeting tap")
                self.rebuildTap()
            } else {
                self.rebuildIfStalled()
            }
        }
        timer.resume()
        playbackWatch = timer
    }

    /// Core Audio can stop calling a running device without any event, as when
    /// the volume of a Bluetooth headset changes during a call. The other side
    /// would then be missing until the end of the meeting. A device that
    /// nothing plays to is not called either, so it counts only while an app
    /// plays. A rebuild that brings nothing back makes the next one wait twice
    /// as long, up to a minute.
    private func rebuildIfStalled() {
        let heard = ioQueue.sync { buffersHeard }
        guard heard == lastHeard else {
            lastHeard = heard
            stalledLooks = 0
            stallLimit = shortestStall
            return
        }
        guard procID != nil, otherProcessPlaysOutput(select == nil ? nil : included)
        else { return }
        stalledLooks += 1
        guard stalledLooks >= stallLimit else { return }
        NSLog("Murmur: the meeting tap went quiet, starting it again")
        stallLimit = min(stallLimit * 2, 60)
        rebuildTap()
    }

    /// Builds the aggregate device around the current default output, which
    /// clocks the tap, and starts reading from it.
    private func startDevice() -> Int32 {
        guard let outputUID = defaultOutputUID() else { return aggregateFailed }
        let description: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Murmur meeting audio",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceMainSubDeviceKey: outputUID,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceSubDeviceListKey: [[kAudioSubDeviceUIDKey: outputUID]],
            kAudioAggregateDeviceTapListKey: [
                [kAudioSubTapDriftCompensationKey: true, kAudioSubTapUIDKey: tapUID],
            ],
        ]
        var aggregate = AudioObjectID(kAudioObjectUnknown)
        guard AudioHardwareCreateAggregateDevice(description as CFDictionary, &aggregate) == noErr
        else { return aggregateFailed }
        aggregateID = aggregate

        guard let format = tapFormat(),
              format.mFormatID == kAudioFormatLinearPCM,
              format.mFormatFlags & kAudioFormatFlagIsFloat != 0,
              format.mBitsPerChannel == 32,
              format.mChannelsPerFrame > 0
        else {
            stopDevice()
            return formatUnsupported
        }
        let channels = Int(format.mChannelsPerFrame)
        let interleaved = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved == 0
        followRate(of: aggregate, tapRate: format.mSampleRate)

        var proc: AudioDeviceIOProcID?
        let status = AudioDeviceCreateIOProcIDWithBlock(&proc, aggregate, ioQueue) {
            [weak self] _, input, _, _, _ in
            self?.deliver(input, channels: channels, interleaved: interleaved)
        }
        guard status == noErr, let proc else {
            stopDevice()
            return deviceFailed
        }
        procID = proc
        guard AudioDeviceStart(aggregate, proc) == noErr else {
            stopDevice()
            return deviceFailed
        }
        return ok
    }

    /// Keeps `frameRate` at the rate `aggregate` runs at, which is the output
    /// device's and not the tap's: a Bluetooth headset drops from 48 kHz to 24
    /// or 16 when an app opens its microphone, before the meeting or during
    /// it, while the tap's own format goes on saying the rate it started with
    /// (always 48 on macOS 26). Frames named after the tap would then play two
    /// or three times too fast, with silence between them. The device keeps
    /// running through the change, so naming the new rate is enough and no
    /// audio is lost.
    private func followRate(of aggregate: AudioObjectID, tapRate: Double) {
        let update = { [weak self] in
            guard let self else { return }
            let rate = property(aggregate, kAudioDevicePropertyNominalSampleRate, as: Float64.self)
            // Handed over in order with the buffers, without a lock.
            self.ioQueue.async { self.frameRate = rate.flatMap { $0 > 0 ? $0 : nil } ?? tapRate }
        }
        let listener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            // One already queued when its device was replaced says nothing of
            // the new one.
            guard let self, !self.stopped, self.aggregateID == aggregate else { return }
            update()
        }
        // Listening before the first look, so no change falls in between.
        var address = nominalRateAddress
        if AudioObjectAddPropertyListenerBlock(aggregate, &address, control, listener) == noErr {
            rateListener = listener
        }
        update()
    }

    private func stopDevice() {
        if let listener = rateListener {
            var address = nominalRateAddress
            AudioObjectRemovePropertyListenerBlock(aggregateID, &address, control, listener)
            rateListener = nil
        }
        if let proc = procID {
            AudioDeviceStop(aggregateID, proc)
            AudioDeviceDestroyIOProcID(aggregateID, proc)
            procID = nil
        }
        if aggregateID != kAudioObjectUnknown {
            AudioHardwareDestroyAggregateDevice(aggregateID)
            aggregateID = AudioObjectID(kAudioObjectUnknown)
        }
    }

    private func destroyTap() {
        if tapID != kAudioObjectUnknown {
            AudioHardwareDestroyProcessTap(tapID)
            tapID = AudioObjectID(kAudioObjectUnknown)
            tapDescription = nil
        }
    }

    func interrupted() -> Bool {
        control.sync {
            guard let downSince else { return false }
            return Date().timeIntervalSince(downSince) >= 3
        }
    }

    /// Headphones plugged in or a Bluetooth device connected: the global tap
    /// keeps hearing everything, but the aggregate device is rebuilt around
    /// the new output. Rust fills the short gap with silence.
    private func listenForOutputChanges() {
        let listener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            guard let self, !self.stopped else { return }
            self.stopDevice()
            self.rebuilds += 1
            self.rebuild(self.rebuilds, retryIn: 0.5)
        }
        var address = defaultOutputAddress
        if AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &address, control, listener) == noErr
        {
            outputListener = listener
        }
    }

    private func stopListeningForOutputChanges() {
        guard let listener = outputListener else { return }
        var address = defaultOutputAddress
        AudioObjectRemovePropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &address, control, listener)
        outputListener = nil
    }

    /// Starts the device, and while that fails (no default output yet, or
    /// one still starting up mid-switch) tries again, waiting twice as long
    /// each time up to 5 seconds, until it works or the tap stops. Runs on
    /// `control`; a later output change replaces the retries of `attempt`.
    private func rebuild(_ attempt: Int, retryIn delay: TimeInterval) {
        guard !stopped, attempt == rebuilds else { return }
        let status = startDevice()
        if status == ok {
            downSince = nil
            // Looks at the device before say nothing of this one.
            stalledLooks = 0
            return
        }
        if downSince == nil { downSince = Date() }
        // The tap itself is gone, as when Core Audio's server restarts: no
        // retry around it can work, so the watch makes a new one.
        if status == formatUnsupported {
            tapMissing = true
            return
        }
        control.asyncAfter(deadline: .now() + delay) { [weak self] in
            self?.rebuild(attempt, retryIn: min(delay * 2, 5))
        }
    }

    /// Mixes the tap's channels down to mono. The aggregate also carries the
    /// output device's own input streams when it has any (a headset), and
    /// the tap's streams come after them, so the tap is read from the end.
    private func deliver(
        _ input: UnsafePointer<AudioBufferList>,
        channels: Int,
        interleaved: Bool
    ) {
        buffersHeard += 1
        let buffers = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
        let tapBuffers = interleaved ? 1 : channels
        guard buffers.count >= tapBuffers else { return }
        let tap = buffers.suffix(tapBuffers)
        guard let first = tap.first else { return }
        // As this buffer says, since the count can change with the device.
        let channels = interleaved ? max(Int(first.mNumberChannels), 1) : channels
        let samplesPerBuffer = Int(first.mDataByteSize) / MemoryLayout<Float>.size
        let frames = interleaved ? samplesPerBuffer / channels : samplesPerBuffer
        guard frames > 0 else { return }

        if mono.count < frames { mono = [Float](repeating: 0, count: frames) }
        let scale = 1 / Float(channels)
        if interleaved {
            guard let data = first.mData?.assumingMemoryBound(to: Float.self) else { return }
            for frame in 0..<frames {
                var sum: Float = 0
                for channel in 0..<channels { sum += data[frame * channels + channel] }
                mono[frame] = sum * scale
            }
        } else {
            for frame in 0..<frames { mono[frame] = 0 }
            for buffer in tap {
                guard let data = buffer.mData?.assumingMemoryBound(to: Float.self),
                      Int(buffer.mDataByteSize) / MemoryLayout<Float>.size >= frames
                else { return }
                for frame in 0..<frames { mono[frame] += data[frame] * scale }
            }
        }
        mono.withUnsafeBufferPointer { pointer in
            callback(context, pointer.baseAddress, Int32(frames), frameRate)
        }
    }

    private func tapFormat() -> AudioStreamBasicDescription? {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioTapPropertyFormat,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var format = AudioStreamBasicDescription()
        var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        guard AudioObjectGetPropertyData(tapID, &address, 0, nil, &size, &format) == noErr
        else { return nil }
        return format
    }
}

private var processListAddress = AudioObjectPropertyAddress(
    mSelector: kAudioHardwarePropertyProcessObjectList,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain)

private var nominalRateAddress = AudioObjectPropertyAddress(
    mSelector: kAudioDevicePropertyNominalSampleRate,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain)

private var defaultOutputAddress = AudioObjectPropertyAddress(
    mSelector: kAudioHardwarePropertyDefaultOutputDevice,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain)

private func defaultOutputDevice() -> AudioObjectID? {
    var address = defaultOutputAddress
    var device = AudioObjectID(kAudioObjectUnknown)
    var size = UInt32(MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(
        AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device) == noErr,
        device != kAudioObjectUnknown
    else { return nil }
    return device
}

private func defaultOutputUID() -> String? {
    guard let device = defaultOutputDevice() else { return nil }
    var uidAddress = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyDeviceUID,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)
    var uid: Unmanaged<CFString>?
    var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
    guard AudioObjectGetPropertyData(device, &uidAddress, 0, nil, &size, &uid) == noErr,
          let uid
    else { return nil }
    return uid.takeRetainedValue() as String
}

/// Whether a process other than Murmur has its audio output running, as
/// Core Audio reports it per process (macOS 14).
@available(macOS 14.0, *)
private func otherProcessPlaysOutput(_ included: Set<AudioObjectID>?) -> Bool {
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyProcessObjectList,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)
    let system = AudioObjectID(kAudioObjectSystemObject)
    var size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(system, &address, 0, nil, &size) == noErr, size > 0
    else { return false }
    var objects = [AudioObjectID](
        repeating: AudioObjectID(kAudioObjectUnknown),
        count: Int(size) / MemoryLayout<AudioObjectID>.size)
    guard AudioObjectGetPropertyData(system, &address, 0, nil, &size, &objects) == noErr
    else { return false }
    let own = getpid()
    return objects.prefix(Int(size) / MemoryLayout<AudioObjectID>.size).contains { object in
        (included?.contains(object) ?? true)
            && property(object, kAudioProcessPropertyIsRunningOutput, as: UInt32.self) == 1
            && property(object, kAudioProcessPropertyPID, as: pid_t.self) != own
    }
}

private func property<T>(
    _ object: AudioObjectID, _ selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal, as _: T.Type
) -> T? {
    var address = AudioObjectPropertyAddress(
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain)
    var size = UInt32(MemoryLayout<T>.size)
    let value = UnsafeMutablePointer<T>.allocate(capacity: 1)
    defer { value.deallocate() }
    guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, value) == noErr
    else { return nil }
    return value.pointee
}

/// Murmur's own audio object, so its sounds stay out of the meeting. Empty
/// when Murmur has not played anything yet and so has no object.
private func ownProcessObjects() -> [AudioObjectID] {
    processObject(getpid()).map { [$0] } ?? []
}

private func processObject(_ process: pid_t) -> AudioObjectID? {
    var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)
    var pid = process
    var object = AudioObjectID(kAudioObjectUnknown)
    var size = UInt32(MemoryLayout<AudioObjectID>.size)
    let status = AudioObjectGetPropertyData(
        AudioObjectID(kAudioObjectSystemObject), &address,
        UInt32(MemoryLayout<pid_t>.size), &pid, &size, &object)
    return status == noErr && object != kAudioObjectUnknown ? object : nil
}

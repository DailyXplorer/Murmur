import EventKit
import Foundation

// Only an explicit switch change may request access. A revoked grant must
// never produce a prompt when the user simply starts a recording.
@_cdecl("murmur_calendar_access")
public func calendarAccess(_ request: Bool) -> Int32 {
    let status = EKEventStore.authorizationStatus(for: .event)
    if #available(macOS 14, *) {
        if status == .fullAccess { return 1 }
    } else if status == .authorized {
        return 1
    }
    guard request else { return status == .notDetermined ? 0 : -1 }
    guard status != .denied && status != .restricted else { return -1 }
    let store = EKEventStore()
    let done = DispatchSemaphore(value: 0)
    // Rust calls this on its blocking pool, never on the main queue.
    let complete: EKEventStoreRequestAccessCompletionHandler = { _, _ in done.signal() }
    if #available(macOS 14, *) {
        store.requestFullAccessToEvents(completion: complete)
    } else {
        store.requestAccess(to: .event, completion: complete)
    }
    done.wait()
    return calendarAccess(false)
}

private struct Candidate: Encodable {
    let start, end: Int64
    let all_day, declined: Bool
    let title: String
    let people, links: [String]

    init(_ event: EKEvent) {
        start = Int64(event.startDate.timeIntervalSince1970 * 1000)
        end = Int64(event.endDate.timeIntervalSince1970 * 1000)
        all_day = event.isAllDay
        let attendees = event.attendees ?? []
        declined = attendees.contains { $0.isCurrentUser && $0.participantStatus == .declined }
        let subject = event.title ?? ""
        title = subject.contains("@") ? "" : subject
        // EventKit can use a mail address as the display name. Never ask a
        // participant for their URL, even as a fallback for a missing name.
        let participants = attendees + (event.organizer.map { [$0] } ?? [])
        people = participants.compactMap { person in
            guard !person.isCurrentUser, let name = person.name, !name.contains("@") else {
                return nil
            }
            return name
        }
        // Keep notes and locations on this side of the bridge. Only possible
        // web hosts are needed to break a tie between simultaneous events.
        links = [event.url?.absoluteString, event.location, event.notes].compactMap { $0 }
            .flatMap { text in
                text.components(separatedBy: .whitespacesAndNewlines).compactMap { token -> String? in
                    let part = token.trimmingCharacters(in: CharacterSet(charactersIn: "<>()[],:;."))
                    let url = URL(string: part.contains("://") ? part : "https://" + part)
                    guard url?.user == nil, url?.password == nil else { return nil }
                    return url?.host
                }
            }
    }
}

@_cdecl("murmur_calendar_events")
public func calendarEvents(_ from: Int64, _ to: Int64) -> UnsafeMutablePointer<CChar>? {
    guard calendarAccess(false) == 1 else { return nil }
    return autoreleasepool {
        let store = EKEventStore()
        let predicate = store.predicateForEvents(
            withStart: Date(timeIntervalSince1970: Double(from) / 1000),
            end: Date(timeIntervalSince1970: Double(to) / 1000), calendars: nil)
        let events = store.events(matching: predicate).map(Candidate.init)
        guard let data = try? JSONEncoder().encode(events) else { return nil }
        return strdup(String(decoding: data, as: UTF8.self))
    }
}

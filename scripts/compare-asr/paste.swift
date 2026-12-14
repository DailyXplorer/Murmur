// A private pasteboard keeps the benchmark independent of the user's clipboard.
import AppKit

let app = NSApplication.shared
let target = NSTextView(frame: .zero)
let board = NSPasteboard.withUniqueName()
defer { board.releaseGlobally() }
while let line = readLine() {
    let text = try JSONDecoder().decode(String.self, from: Data(line.utf8))
    board.clearContents()
    target.string = ""
    guard board.setString(text, forType: .string), target.readSelection(from: board),
          target.string == text else { fatalError("Paste failed") }
    print("ok")
    fflush(nil)
}

// Shows the desktop to the checks and moves it, with what macOS brings along.
//   window <process>    tells about the window of a process
//   computed <process>  prints for how many seconds a process has computed
//   press <x> <y>       presses the primary button of the mouse
//   drag <x> <y> <to x> <to y>  moves the mouse with that button down
//   type <letters>      types letters
//   escape              presses the Escape key
//   enter               presses the Return key
//   shortcut <letter>   presses a letter with Command
//   read-clipboard      prints the text on the clipboard
//   write-clipboard <text>
//   read-picture <file>   writes the PNG on the clipboard into a file
//   write-picture <file>  puts the bytes of a file on the clipboard as a PNG
//   write-bitmap <file>   puts a picture on the clipboard as a TIFF alone
//   state <process>     tells whether a process is the active app
//   close <process>     presses the close button of the window of a process
import AppKit
import CoreGraphics
import Foundation

func fail(_ reason: String) -> Never {
    FileHandle.standardError.write((reason + "\n").data(using: .utf8)!)
    exit(1)
}

func text(_ index: Int) -> String {
    guard CommandLine.arguments.count > index else { fail("argument \(index) is missing") }
    return CommandLine.arguments[index]
}

func number(_ index: Int) -> Int {
    guard let value = Int(text(index)) else { fail("argument \(index) is no number") }
    return value
}

func post(_ event: CGEvent?) {
    guard let event = event else { fail("the system made no event") }
    event.post(tap: .cghidEventTap)
    usleep(100_000)
}

func press(_ point: CGPoint) {
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        post(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left))
    }
}

func drag(from start: CGPoint, to end: CGPoint) {
    func send(_ type: CGEventType, _ point: CGPoint) {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
        else { fail("the system made no event") }
        event.post(tap: .cghidEventTap)
        usleep(30_000)
    }
    send(.mouseMoved, start)
    send(.leftMouseDown, start)
    let steps = 40
    for step in 1...steps {
        let part = Double(step) / Double(steps)
        send(.leftMouseDragged, CGPoint(x: start.x + (end.x - start.x) * part, y: start.y + (end.y - start.y) * part))
    }
    usleep(300_000)
    send(.leftMouseUp, end)
}

func key(_ code: CGKeyCode, down: Bool, command: Bool) {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
    event?.flags = command ? .maskCommand : []
    post(event)
}

func letters(_ letters: String, command: Bool) {
    let codes: [Character: CGKeyCode] = ["a": 0, "s": 1, "d": 2, "z": 6, "c": 8, "v": 9]
    for letter in letters {
        guard let code = codes[letter] else { fail("no key for \(letter)") }
        key(code, down: true, command: command)
        key(code, down: false, command: command)
    }
}

func windows() -> [[String: Any]] {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    return CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
}

func bounds(of process: Int) -> CGRect? {
    let window = windows().first { ($0[kCGWindowOwnerPID as String] as? Int) == process }
    guard let sides = window?[kCGWindowBounds as String] as? [String: Double],
        let x = sides["X"], let y = sides["Y"], let width = sides["Width"], let height = sides["Height"]
    else { return nil }
    return CGRect(x: x, y: y, width: width, height: height)
}

func tellWindow(of process: Int) {
    let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    let console = session?["kCGSSessionOnConsoleKey"] as? Bool ?? false
    let locked = session?["CGSSessionScreenIsLocked"] as? Bool ?? false
    let screen = CGDisplayBounds(CGMainDisplayID())
    var about = "session \(session != nil), on the console \(console), locked \(locked)"
    about += ", may capture \(CGPreflightScreenCaptureAccess()), may post \(CGPreflightPostEventAccess())"
    about += ", screen \(Int(screen.width)) by \(Int(screen.height))"

    let window = bounds(of: process)
    if let window = window {
        print("center \(Int(window.midX)) \(Int(window.midY))")
        about += ", window \(Int(window.minX)) \(Int(window.minY)) to \(Int(window.maxX)) \(Int(window.maxY))"
    } else {
        about += ", no window among \(windows().count)"
    }
    print("visible \(window != nil && console && !locked ? "yes" : "no")")
    print("about \(about)")
}

func tellComputed(of process: Int) {
    var usage = rusage_info_v2()
    let result = withUnsafeMutablePointer(to: &usage) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
            proc_pid_rusage(pid_t(process), RUSAGE_INFO_V2, $0)
        }
    }
    guard result == 0 else { fail("the system tells no times of the process") }
    var base = mach_timebase_info_data_t()
    mach_timebase_info(&base)
    let ticks = Double(usage.ri_user_time + usage.ri_system_time)
    print(ticks * Double(base.numer) / Double(base.denom) / 1_000_000_000)
}

func tellState(of process: Int) {
    let front = NSWorkspace.shared.frontmostApplication
    print("in front is \(front?.localizedName ?? "nothing"), process \(front?.processIdentifier ?? 0)")
    guard let app = NSRunningApplication(processIdentifier: pid_t(process)) else {
        return print("the system knows no app of the process \(process)")
    }
    print("active \(app.isActive), launched \(app.isFinishedLaunching), policy \(app.activationPolicy.rawValue)")
}

switch CommandLine.arguments.dropFirst().first ?? "" {
case "window":
    tellWindow(of: number(2))
case "state":
    tellState(of: number(2))
case "computed":
    tellComputed(of: number(2))
case "press":
    press(CGPoint(x: number(2), y: number(3)))
case "drag":
    drag(from: CGPoint(x: number(2), y: number(3)), to: CGPoint(x: number(4), y: number(5)))
case "type":
    letters(text(2), command: false)
case "escape":
    let escape: CGKeyCode = 53
    key(escape, down: true, command: false)
    key(escape, down: false, command: false)
case "enter":
    let enter: CGKeyCode = 36
    key(enter, down: true, command: false)
    key(enter, down: false, command: false)
case "shortcut":
    let command: CGKeyCode = 55
    key(command, down: true, command: true)
    letters(text(2), command: true)
    key(command, down: false, command: false)
case "read-clipboard":
    print(NSPasteboard.general.string(forType: .string) ?? "")
case "write-clipboard":
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text(2), forType: .string)
case "read-picture":
    guard let png = NSPasteboard.general.data(forType: .png) else { fail("the clipboard has no PNG") }
    try png.write(to: URL(fileURLWithPath: text(2)))
case "write-picture":
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setData(try Data(contentsOf: URL(fileURLWithPath: text(2))), forType: .png)
case "write-bitmap":
    guard let tiff = NSImage(contentsOfFile: text(2))?.tiffRepresentation else { fail("the file has no picture") }
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setData(tiff, forType: .tiff)
case "close":
    guard let window = bounds(of: number(2)) else { fail("the process has no window") }
    press(CGPoint(x: window.minX + 17, y: window.minY + 15))
default:
    fail("no such action")
}

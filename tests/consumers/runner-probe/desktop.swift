// Shows the desktop to the probe and moves it, with what macOS brings along.
//   window <process>    tells about the window of a process
//   press <x> <y>       presses the primary button of the mouse
//   key                 presses the key A
import CoreGraphics
import Foundation

func fail(_ reason: String) -> Never {
    FileHandle.standardError.write((reason + "\n").data(using: .utf8)!)
    exit(1)
}

func number(_ index: Int) -> Int {
    guard CommandLine.arguments.count > index, let value = Int(CommandLine.arguments[index]) else {
        fail("argument \(index) is no number")
    }
    return value
}

func post(_ event: CGEvent?) {
    guard let event = event else { fail("the system made no event") }
    event.post(tap: .cghidEventTap)
    usleep(100_000)
}

func tellWindow(of process: Int) {
    let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    let console = session?["kCGSSessionOnConsoleKey"] as? Bool ?? false
    let locked = session?["CGSSessionScreenIsLocked"] as? Bool ?? false
    let screen = CGDisplayBounds(CGMainDisplayID())
    var about = "session \(session != nil), on the console \(console), locked \(locked)"
    about += ", may capture \(CGPreflightScreenCaptureAccess()), may post \(CGPreflightPostEventAccess())"
    about += ", screen \(Int(screen.width)) by \(Int(screen.height))"

    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
    let window = windows.first { ($0[kCGWindowOwnerPID as String] as? Int) == process }
    if let sides = window?[kCGWindowBounds as String] as? [String: Double],
        let x = sides["X"], let y = sides["Y"], let width = sides["Width"], let height = sides["Height"]
    {
        print("center \(Int(x + width / 2)) \(Int(y + height / 2))")
        about += ", window \(Int(x)) \(Int(y)) to \(Int(x + width)) \(Int(y + height))"
    } else {
        about += ", no window among \(windows.count)"
    }
    print("visible \(window != nil && console && !locked ? "yes" : "no")")
    print("about \(about)")
}

switch CommandLine.arguments.dropFirst().first ?? "" {
case "window":
    tellWindow(of: number(2))
case "press":
    let point = CGPoint(x: number(2), y: number(3))
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        post(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left))
    }
case "key":
    for down in [true, false] {
        post(CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down))
    }
default:
    fail("no such action")
}

//! GlideProbe: prints Accessibility, Input Monitoring, and focused-field diagnostics. Exits 0 without permissions.
//!
//! Usage: GlideProbe [--show-text] [--tap-seconds N]
//!   --show-text     print the prefix text. Local debugging only. Off by default.
//!   --tap-seconds   run a passive key tap for N seconds (1-60) and print key counts. Never consumes keys.

import Foundation
import GlideAX
import GlideCore
import GlideTap

private let usage = "usage: GlideProbe [--show-text] [--tap-seconds N]\n"

private struct Options {
    var showText = false
    var tapSeconds: Int?
}

private func parse(_ arguments: [String]) -> Options? {
    var options = Options()
    var index = 0
    while index < arguments.count {
        switch arguments[index] {
        case "--show-text":
            options.showText = true
        case "--tap-seconds":
            index += 1
            guard index < arguments.count, let seconds = Int(arguments[index]), (1...60).contains(seconds) else {
                return nil
            }
            options.tapSeconds = seconds
        default:
            return nil
        }
        index += 1
    }
    return options
}

private final class PassiveCounter: KeyHandler {
    private let lock = NSLock()
    private var tabs = 0
    private var others = 0

    /// Counts only; never consumes a key.
    func handle(_ key: KeyClass) -> TapDecision {
        lock.lock()
        defer { lock.unlock() }
        switch key {
        case .tab: tabs += 1
        case .other: others += 1
        }
        return .passThrough
    }

    var summary: (tabs: Int, others: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (tabs, others)
    }
}

private func yesNo(_ value: Bool) -> String {
    value ? "yes" : "no"
}

private func printStatus() {
    print("accessibility trusted: \(yesNo(AccessibilityPermission.isTrusted))")
    print("input monitoring granted: \(yesNo(InputMonitoringPermission.isGranted))")
    print("secure input enabled: \(yesNo(AccessibilityPermission.isSecureInputEnabled))")
}

private func printFocus(showText: Bool) {
    guard AccessibilityPermission.isTrusted else {
        print("focused field: unavailable (Accessibility not granted)")
        return
    }
    guard !AccessibilityPermission.isSecureInputEnabled else {
        print("focused field: suppressed (secure input enabled)")
        return
    }
    guard let inspection = FocusInspector.inspect() else {
        print("focused field: none")
        return
    }
    print("focused app: \(inspection.bundleID ?? "unknown")")
    print("role: \(inspection.role ?? "none")")
    print("subrole: \(inspection.subrole ?? "none")")
    print("secure field: \(yesNo(inspection.isSecure))")
    if let rect = inspection.caretRect {
        print(String(format: "caret rect: x=%.1f y=%.1f w=%.1f h=%.1f", rect.minX, rect.minY, rect.width, rect.height))
    } else {
        print("caret rect: unknown")
    }
    guard let prefix = inspection.prefix else {
        print("prefix: not read")
        return
    }
    print("prefix bytes: \(prefix.utf8.count)")
    if showText {
        print("prefix text: \(prefix)")
    }
}

private func runTap(seconds: Int) {
    guard InputMonitoringPermission.isGranted else {
        print("tap: not started (Input Monitoring not granted)")
        return
    }
    let counter = PassiveCounter()
    let tap = KeyTap(handler: counter)
    do {
        try tap.start()
    } catch {
        print("tap: not started (\(error))")
        return
    }
    Thread.sleep(forTimeInterval: TimeInterval(seconds))
    tap.stop()
    let summary = counter.summary
    print("tap: ran \(seconds)s, tab keys \(summary.tabs), other keys \(summary.others)")
}

guard let options = parse(Array(CommandLine.arguments.dropFirst())) else {
    FileHandle.standardError.write(Data(usage.utf8))
    exit(2)
}

print("GlideProbe")
printStatus()
printFocus(showText: options.showText)
if let seconds = options.tapSeconds {
    runTap(seconds: seconds)
}
exit(0)

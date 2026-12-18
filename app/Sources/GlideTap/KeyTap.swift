//! Session-level keyDown tap that asks a `KeyHandler` whether to consume each key.

import CoreGraphics
import Foundation
import GlideCore

public enum InputMonitoringPermission {
    /// True when Input Monitoring is granted (CGPreflightListenEventAccess). Does not prompt.
    public static var isGranted: Bool {
        CGPreflightListenEventAccess()
    }
}

public enum KeyTapError: Error, Equatable, Sendable {
    case alreadyRunning
    /// The event tap could not be created. Usually Input Monitoring or Accessibility is not granted.
    case creationFailed
}

/// Watches keyDown events for the whole login session and consumes only the keys the handler asks to consume.
///
/// Tab (keycode 48) with no Command, Control, Option, or Shift is classified `.tab`. Every other key, including
/// modified Tab, is `.other`. The handler runs on the tap's own thread and must return quickly.
/// Events are returned unchanged unless the handler returns `.consume`.
public final class KeyTap {
    private static let tabKeyCode: Int64 = 48
    private static let blockingModifiers: CGEventFlags = [.maskCommand, .maskControl, .maskAlternate, .maskShift]

    private let handler: KeyHandler
    private let lock = NSLock()
    private var port: CFMachPort?
    private var runLoop: CFRunLoop?
    private var source: CFRunLoopSource?

    public init(handler: KeyHandler) {
        self.handler = handler
    }

    /// Installs the tap and starts its run loop thread. Throws `creationFailed` without the required permissions.
    /// The thread retains this object until `stop()` ends its run loop.
    public func start() throws {
        let (tap, source) = try install()
        let ready = DispatchSemaphore(value: 0)
        let thread = Thread { [self] in
            let loop = CFRunLoopGetCurrent()
            lock.lock()
            runLoop = loop
            lock.unlock()
            CFRunLoopAddSource(loop, source, .commonModes)
            ready.signal()
            while isCurrent(loop) {
                CFRunLoopRunInMode(.defaultMode, 1, false)
            }
            CFRunLoopRemoveSource(loop, source, .commonModes)
        }
        thread.name = "app.glide.key-tap"
        thread.start()
        ready.wait()
        CGEvent.tapEnable(tap: tap, enable: true)
    }

    private func install() throws -> (CFMachPort, CFRunLoopSource) {
        lock.lock()
        defer { lock.unlock() }
        guard port == nil else {
            throw KeyTapError.alreadyRunning
        }
        let mask = CGEventMask(1) << CGEventMask(CGEventType.keyDown.rawValue)
        guard let tap = CGEvent.tapCreate(
            tap: .cgSessionEventTap,
            place: .headInsertEventTap,
            options: .defaultTap,
            eventsOfInterest: mask,
            callback: keyTapCallback,
            userInfo: Unmanaged.passUnretained(self).toOpaque()
        ), let source = CFMachPortCreateRunLoopSource(nil, tap, 0) else {
            throw KeyTapError.creationFailed
        }
        port = tap
        self.source = source
        return (tap, source)
    }

    /// Disables the tap, stops its thread, and releases the thread's reference. Safe to call more than once.
    public func stop() {
        lock.lock()
        defer { lock.unlock() }
        guard let tap = port else {
            return
        }
        CGEvent.tapEnable(tap: tap, enable: false)
        if let loop = runLoop {
            CFRunLoopStop(loop)
        }
        port = nil
        source = nil
        runLoop = nil
    }

    private func isCurrent(_ loop: CFRunLoop?) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return runLoop === loop
    }

    fileprivate func process(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
        switch type {
        case .keyDown:
            let decision = handler.handle(Self.classify(event))
            return decision == .consume ? nil : Unmanaged.passUnretained(event)
        case .tapDisabledByTimeout:
            lock.lock()
            let tap = port
            lock.unlock()
            if let tap {
                CGEvent.tapEnable(tap: tap, enable: true)
            }
            return Unmanaged.passUnretained(event)
        default:
            return Unmanaged.passUnretained(event)
        }
    }

    static func classify(_ event: CGEvent) -> KeyClass {
        guard event.getIntegerValueField(.keyboardEventKeycode) == tabKeyCode,
              event.flags.intersection(blockingModifiers).isEmpty else {
            return .other
        }
        return .tab
    }
}

private let keyTapCallback: CGEventTapCallBack = { _, type, event, userInfo in
    guard let userInfo else {
        return Unmanaged.passUnretained(event)
    }
    let tap = Unmanaged<KeyTap>.fromOpaque(userInfo).takeUnretainedValue()
    return tap.process(type: type, event: event)
}

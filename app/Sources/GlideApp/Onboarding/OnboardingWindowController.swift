import AppKit
import SwiftUI

@MainActor
final class OnboardingWindowController: NSWindowController {
    init(permissions: PermissionMonitor, onDone: @escaping () -> Void) {
        let hosting = NSHostingController(rootView: OnboardingView(permissions: permissions, onDone: onDone))
        let window = NSWindow(contentViewController: hosting)
        window.title = "Set Up Glide"
        window.styleMask = [.titled, .closable]
        window.isReleasedWhenClosed = false
        super.init(window: window)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is unavailable")
    }

    func present() {
        showWindow(nil)
        window?.center()
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

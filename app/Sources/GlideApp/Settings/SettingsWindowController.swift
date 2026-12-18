import AppKit
import SwiftUI

@MainActor
final class SettingsWindowController: NSWindowController {
    private let navigation = SettingsNavigation()

    init(
        settings: AppSettings,
        permissions: PermissionMonitor,
        engine: GlideEngine,
        keys: APIKeyStoring,
        onShowSetup: @escaping () -> Void
    ) {
        let root = SettingsView(
            settings: settings,
            navigation: navigation,
            permissions: permissions,
            engine: engine,
            keys: keys,
            onShowSetup: onShowSetup
        )
        let window = NSWindow(contentViewController: NSHostingController(rootView: root))
        window.title = "Glide Settings"
        window.styleMask = [.titled, .closable]
        window.isReleasedWhenClosed = false
        super.init(window: window)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is unavailable")
    }

    func present(tab: SettingsTab? = nil, showCloudDisclosure: Bool = false) {
        if let tab { navigation.tab = tab }
        if showCloudDisclosure { navigation.showsCloudDisclosure = true }
        showWindow(nil)
        window?.center()
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

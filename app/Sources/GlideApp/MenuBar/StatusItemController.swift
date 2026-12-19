import AppKit
import Combine

/// The menu bar item and its menu. The icon shows cloud use: `sparkles` while cloud is active, and `cloud.fill` while a
/// cloud request is in flight. Both are the visible indicator required by SPEC section 2, rule 9.
@MainActor
final class StatusItemController: NSObject {
    private let settings: AppSettings
    private let cloudActivity: CloudActivityMonitor
    private let onToggleCloud: () -> Void
    private let onOpenAllowedApps: () -> Void
    private let onOpenSettings: () -> Void

    private let statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let menu = NSMenu()
    private let enableItem = NSMenuItem(title: "Enable Glide", action: nil, keyEquivalent: "")
    private let cloudItem = NSMenuItem(title: "Cloud: Off", action: nil, keyEquivalent: "")
    private var cancellable: AnyCancellable?
    private var activityCancellable: AnyCancellable?

    init(
        settings: AppSettings,
        cloudActivity: CloudActivityMonitor,
        onToggleCloud: @escaping () -> Void,
        onOpenAllowedApps: @escaping () -> Void,
        onOpenSettings: @escaping () -> Void
    ) {
        self.settings = settings
        self.cloudActivity = cloudActivity
        self.onToggleCloud = onToggleCloud
        self.onOpenAllowedApps = onOpenAllowedApps
        self.onOpenSettings = onOpenSettings
        super.init()
        buildMenu()
        statusItem.menu = menu
        cancellable = settings.objectWillChange
            .receive(on: RunLoop.main)
            .sink { [weak self] _ in self?.refresh() }
        activityCancellable = cloudActivity.$isInFlight
            .receive(on: RunLoop.main)
            .sink { [weak self] _ in self?.refresh() }
        refresh()
    }

    private func buildMenu() {
        enableItem.target = self
        enableItem.action = #selector(toggleEnabled)
        menu.addItem(enableItem)

        cloudItem.target = self
        cloudItem.action = #selector(toggleCloud)
        menu.addItem(cloudItem)

        menu.addItem(.separator())

        let allowedItem = NSMenuItem(title: "Allowed Apps…", action: #selector(openAllowedApps), keyEquivalent: "")
        allowedItem.target = self
        menu.addItem(allowedItem)

        let settingsItem = NSMenuItem(title: "Settings…", action: #selector(openSettings), keyEquivalent: ",")
        settingsItem.target = self
        menu.addItem(settingsItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: "Quit Glide", action: #selector(quit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)
    }

    private func refresh() {
        enableItem.state = settings.enabled ? .on : .off
        cloudItem.state = settings.cloudEnabled ? .on : .off
        cloudItem.title = settings.cloudEnabled
            ? "Cloud: On (\(settings.primaryProvider.displayName) first)"
            : "Cloud: Off"

        let symbol = settings.cloudActive ? (cloudActivity.isInFlight ? "cloud.fill" : "sparkles") : "text.cursor"
        let image = NSImage(systemSymbolName: symbol, accessibilityDescription: "Glide")
        image?.isTemplate = true
        statusItem.button?.image = image
        statusItem.button?.title = image == nil ? "Glide" : ""
        statusItem.button?.appearsDisabled = !settings.enabled
        statusItem.button?.toolTip = tooltip
    }

    private var tooltip: String {
        if !settings.enabled { return "Glide is off" }
        if !settings.cloudActive { return "Glide is on. Cloud is off." }
        return cloudActivity.isInFlight ? "Glide is on. A cloud request is in progress." : "Glide is on. Cloud completions are active."
    }

    @objc private func toggleEnabled() {
        settings.enabled.toggle()
    }

    @objc private func toggleCloud() {
        onToggleCloud()
    }

    @objc private func openAllowedApps() {
        onOpenAllowedApps()
    }

    @objc private func openSettings() {
        onOpenSettings()
    }

    @objc private func quit() {
        NSApp.terminate(nil)
    }
}

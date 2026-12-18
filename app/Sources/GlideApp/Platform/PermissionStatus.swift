import AppKit
import ApplicationServices
import Combine
import CoreGraphics
import GlideAX
import GlideTap

/// Accessibility and Input Monitoring trust checks. These read only permission state, never field text.
/// The checks come from the platform modules. The prompts stay here because they are user-facing.
enum PermissionStatus {
    enum Pane {
        case accessibility
        case inputMonitoring
    }

    static var accessibilityGranted: Bool { AccessibilityPermission.isTrusted }

    static var inputMonitoringGranted: Bool { InputMonitoringPermission.isGranted }

    /// Shows the system Accessibility prompt when the app is not yet trusted.
    @discardableResult
    static func requestAccessibility() -> Bool {
        let options = ["AXTrustedCheckOptionPrompt" as CFString: true] as CFDictionary
        return AXIsProcessTrustedWithOptions(options)
    }

    /// Shows the system Input Monitoring prompt when access has not been decided.
    @discardableResult
    static func requestInputMonitoring() -> Bool {
        CGRequestListenEventAccess()
    }

    static func openSettings(_ pane: Pane) {
        let anchor: String
        switch pane {
        case .accessibility: anchor = "Privacy_Accessibility"
        case .inputMonitoring: anchor = "Privacy_ListenEvent"
        }
        guard let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(anchor)") else {
            return
        }
        NSWorkspace.shared.open(url)
    }
}

/// Publishes permission state so onboarding and settings update without a relaunch.
@MainActor
final class PermissionMonitor: ObservableObject {
    @Published private(set) var accessibilityGranted = PermissionStatus.accessibilityGranted
    @Published private(set) var inputMonitoringGranted = PermissionStatus.inputMonitoringGranted

    private var cancellable: AnyCancellable?

    init() {
        cancellable = Timer.publish(every: 1, on: .main, in: .common)
            .autoconnect()
            .sink { [weak self] _ in
                Task { @MainActor in self?.refresh() }
            }
    }

    func refresh() {
        let accessibility = PermissionStatus.accessibilityGranted
        let inputMonitoring = PermissionStatus.inputMonitoringGranted
        if accessibility != accessibilityGranted { accessibilityGranted = accessibility }
        if inputMonitoring != inputMonitoringGranted { inputMonitoringGranted = inputMonitoring }
    }
}

import AppKit
import Combine

/// Owns the shell's state and windows and connects them to the engine seam.
///
/// Settings and permission changes are pushed to `GlideEngine`. The engine is the only place that reads fields,
/// sends cloud requests, or inserts text.
@MainActor
final class AppController {
    private let settings: AppSettings
    private let engine: GlideEngine
    private let keys: APIKeyStoring
    private let permissions = PermissionMonitor()

    private var statusItem: StatusItemController?
    private var settingsWindow: SettingsWindowController?
    private var onboardingWindow: OnboardingWindowController?
    private var cancellables = Set<AnyCancellable>()

    init(settings: AppSettings, engine: GlideEngine, keys: APIKeyStoring) {
        self.settings = settings
        self.engine = engine
        self.keys = keys
    }

    func start() {
        statusItem = StatusItemController(
            settings: settings,
            cloudActivity: engine.cloudActivity,
            onToggleCloud: { [weak self] in self?.toggleCloudFromMenu() },
            onOpenAllowedApps: { [weak self] in self?.showSettings(tab: .allowedApps) },
            onOpenSettings: { [weak self] in self?.showSettings() }
        )

        settings.objectWillChange
            .receive(on: RunLoop.main)
            .sink { [weak self] _ in
                guard let self else { return }
                self.engine.apply(self.settings.engineConfiguration)
            }
            .store(in: &cancellables)

        Publishers.CombineLatest(permissions.$accessibilityGranted, permissions.$inputMonitoringGranted)
            .dropFirst()
            .receive(on: RunLoop.main)
            .sink { [weak self] _ in
                guard let self else { return }
                self.engine.apply(self.settings.engineConfiguration)
            }
            .store(in: &cancellables)

        settings.$enabled
            .dropFirst()
            .filter { $0 }
            .sink { [weak self] _ in self?.showOnboardingIfPermissionsMissing() }
            .store(in: &cancellables)

        engine.apply(settings.engineConfiguration)

        if !settings.onboardingCompleted {
            showOnboarding()
        }
    }

    private func toggleCloudFromMenu() {
        if settings.cloudEnabled {
            settings.cloudEnabled = false
        } else {
            showSettings(tab: .cloud, showCloudDisclosure: true)
        }
    }

    private func showSettings(tab: SettingsTab? = nil, showCloudDisclosure: Bool = false) {
        if settingsWindow == nil {
            settingsWindow = SettingsWindowController(
                settings: settings,
                permissions: permissions,
                engine: engine,
                keys: keys,
                onShowSetup: { [weak self] in self?.showOnboarding() }
            )
        }
        settingsWindow?.present(tab: tab, showCloudDisclosure: showCloudDisclosure)
    }

    private func showOnboarding() {
        if onboardingWindow == nil {
            onboardingWindow = OnboardingWindowController(
                permissions: permissions,
                onDone: { [weak self] in self?.finishOnboarding() }
            )
        }
        onboardingWindow?.present()
    }

    private func finishOnboarding() {
        settings.onboardingCompleted = true
        onboardingWindow?.close()
    }

    private func showOnboardingIfPermissionsMissing() {
        guard !(PermissionStatus.accessibilityGranted && PermissionStatus.inputMonitoringGranted) else { return }
        showOnboarding()
    }
}

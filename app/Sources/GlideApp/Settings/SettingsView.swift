import SwiftUI

enum SettingsTab: Hashable {
    case general
    case allowedApps
    case cloud
}

/// Lets the menu bar drive the settings window to a specific tab or sheet.
@MainActor
final class SettingsNavigation: ObservableObject {
    @Published var tab: SettingsTab = .general
    @Published var showsCloudDisclosure = false
}

struct SettingsView: View {
    @ObservedObject var settings: AppSettings
    @ObservedObject var navigation: SettingsNavigation
    @ObservedObject var permissions: PermissionMonitor
    let engine: GlideEngine
    let keys: APIKeyStoring
    let onShowSetup: () -> Void

    var body: some View {
        TabView(selection: $navigation.tab) {
            GeneralSettingsView(
                settings: settings,
                permissions: permissions,
                engineConnected: engine.isConnected,
                onShowSetup: onShowSetup
            )
            .tabItem { Label("General", systemImage: "gearshape") }
            .tag(SettingsTab.general)

            AllowedAppsView(settings: settings)
                .tabItem { Label("Allowed Apps", systemImage: "app.badge.checkmark") }
                .tag(SettingsTab.allowedApps)

            CloudSettingsView(settings: settings, navigation: navigation, keys: keys)
                .tabItem { Label("Cloud", systemImage: "cloud") }
                .tag(SettingsTab.cloud)
        }
        .frame(width: 600, height: 480)
    }
}

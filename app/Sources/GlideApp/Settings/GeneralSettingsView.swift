import SwiftUI

struct GeneralSettingsView: View {
    @ObservedObject var settings: AppSettings
    @ObservedObject var permissions: PermissionMonitor
    let engineConnected: Bool
    let onShowSetup: () -> Void

    var body: some View {
        Form {
            Section {
                Toggle("Enable Glide", isOn: $settings.enabled)
                Toggle("Autocorrect misspelled words", isOn: $settings.autocorrect)
            } footer: {
                Text("Glide reads nothing until you enable it and allow at least one app. Turning it off stops all reading at once. Glide never reads secure fields.")
            }

            Section("Permissions") {
                PermissionStatusRow(title: "Accessibility", granted: permissions.accessibilityGranted)
                PermissionStatusRow(title: "Input Monitoring", granted: permissions.inputMonitoringGranted)
                Button("Set Up Permissions…", action: onShowSetup)
            }

            if !engineConnected {
                Section {
                    Label(
                        "The completion engine is not connected in this build, so Glide will not suggest or correct text yet.",
                        systemImage: "exclamationmark.triangle"
                    )
                    .foregroundStyle(.secondary)
                }
            }
        }
        .formStyle(.grouped)
        .padding()
    }
}

struct PermissionStatusRow: View {
    let title: String
    let granted: Bool

    var body: some View {
        LabeledContent(title) {
            Label(granted ? "Granted" : "Not granted", systemImage: granted ? "checkmark.circle.fill" : "xmark.circle")
                .foregroundStyle(granted ? Color.green : Color.secondary)
        }
    }
}

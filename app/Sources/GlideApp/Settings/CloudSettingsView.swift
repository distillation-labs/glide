import SwiftUI

struct CloudSettingsView: View {
    @ObservedObject var settings: AppSettings
    @ObservedObject var navigation: SettingsNavigation
    let keys: APIKeyStoring

    var body: some View {
        Form {
            Section {
                Toggle("Use cloud completions", isOn: cloudBinding)
                Picker("Primary provider", selection: $settings.primaryProvider) {
                    ForEach(CloudProviderChoice.allCases) { provider in
                        Text(provider.displayName).tag(provider)
                    }
                }
                LabeledContent("Fallback") {
                    Text(settings.primaryProvider.fallback.displayName)
                        .foregroundStyle(.secondary)
                }
            } footer: {
                Text("Cloud sends at most \(CloudDisclosure.maxContextBytes) bytes before the cursor, only from allowed apps. Turning it off takes effect immediately.")
            }

            Section {
                APIKeyRow(provider: .openAI, keys: keys)
                APIKeyRow(provider: .anthropic, keys: keys)
            } header: {
                Text("API keys")
            } footer: {
                Text("Keys are stored in the Keychain. They are never written to files or logs.")
            }
        }
        .formStyle(.grouped)
        .padding()
        .sheet(isPresented: $navigation.showsCloudDisclosure) {
            CloudDisclosureSheet(
                disclosure: CloudDisclosure(apps: settings.allowedBundleIDs, primary: settings.primaryProvider),
                onCancel: { navigation.showsCloudDisclosure = false },
                onTurnOn: {
                    settings.cloudEnabled = true
                    navigation.showsCloudDisclosure = false
                }
            )
        }
    }

    /// Turning cloud on always goes through the disclosure sheet. Turning it off is immediate.
    private var cloudBinding: Binding<Bool> {
        Binding(
            get: { settings.cloudEnabled },
            set: { newValue in
                if newValue {
                    navigation.showsCloudDisclosure = true
                } else {
                    settings.cloudEnabled = false
                }
            }
        )
    }
}

struct APIKeyRow: View {
    let provider: CloudProviderChoice
    let keys: APIKeyStoring

    @State private var draft = ""
    @State private var message: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                SecureField("\(provider.displayName) API key", text: $draft)
                    .disabled(!keys.isAvailable)
                Button("Save") { save() }
                    .disabled(!keys.isAvailable || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Button("Remove") { remove() }
                    .disabled(!keys.isAvailable || !keys.hasKey(for: provider))
            }
            Text(statusText)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private var statusText: String {
        if let message { return message }
        if !keys.isAvailable { return "Key storage is not connected in this build." }
        return keys.hasKey(for: provider) ? "A key is stored in the Keychain." : "No key stored."
    }

    private func save() {
        let key = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = ""
        do {
            try keys.saveKey(key, for: provider)
            message = "Key saved to the Keychain."
        } catch {
            message = "Could not save the key. \(error.localizedDescription)"
        }
    }

    private func remove() {
        do {
            try keys.deleteKey(for: provider)
            message = "Key removed."
        } catch {
            message = "Could not remove the key. \(error.localizedDescription)"
        }
    }
}

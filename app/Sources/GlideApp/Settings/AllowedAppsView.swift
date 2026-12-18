import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct AllowedAppsView: View {
    @ObservedObject var settings: AppSettings
    @State private var manualBundleID = ""
    @State private var selection: String?

    private var trimmedManualID: String {
        manualBundleID.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Glide reads and suggests only in these apps. Every other app is never read.")
                .foregroundStyle(.secondary)

            if settings.allowedBundleIDs.isEmpty {
                ContentUnavailableLabel()
            } else {
                List(selection: $selection) {
                    ForEach(settings.allowedBundleIDs, id: \.self) { bundleID in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(displayName(for: bundleID))
                            Text(bundleID)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        .tag(bundleID)
                    }
                }
                .frame(minHeight: 220)
            }

            HStack {
                TextField("Bundle ID, for example com.apple.TextEdit", text: $manualBundleID)
                    .onSubmit(addManualBundleID)
                Button("Add", action: addManualBundleID)
                    .disabled(!AllowedApps.isValidBundleID(trimmedManualID))
            }

            HStack {
                Button("Choose App…", action: chooseApps)
                Spacer()
                Button("Remove", action: removeSelection)
                    .disabled(selection == nil)
            }
        }
        .padding()
    }

    private func addManualBundleID() {
        guard AllowedApps.isValidBundleID(trimmedManualID) else { return }
        settings.addAllowedApp(trimmedManualID)
        manualBundleID = ""
    }

    private func chooseApps() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.application]
        panel.directoryURL = URL(fileURLWithPath: "/Applications")
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Allow"
        guard panel.runModal() == .OK else { return }
        for url in panel.urls {
            if let bundleID = Bundle(url: url)?.bundleIdentifier {
                settings.addAllowedApp(bundleID)
            }
        }
    }

    private func removeSelection() {
        guard let selection else { return }
        settings.removeAllowedApp(selection)
        self.selection = nil
    }

    private func displayName(for bundleID: String) -> String {
        guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleID) else {
            return "Not installed"
        }
        return FileManager.default.displayName(atPath: url.path)
    }
}

private struct ContentUnavailableLabel: View {
    var body: some View {
        VStack(spacing: 6) {
            Image(systemName: "app.dashed")
                .font(.largeTitle)
                .foregroundStyle(.secondary)
            Text("No apps allowed")
                .font(.headline)
            Text("Add an app to let Glide work there. Until then Glide reads nothing.")
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity, minHeight: 220)
    }
}

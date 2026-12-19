import SwiftUI

struct OnboardingView: View {
    @ObservedObject var permissions: PermissionMonitor
    let onDone: () -> Void

    private var bothGranted: Bool {
        permissions.accessibilityGranted && permissions.inputMonitoringGranted
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Set up Glide")
                .font(.title2.bold())

            Text("Glide suggests completions and spelling fixes where you type. It reads text only in apps you allow, never reads secure fields, and sends nothing to the cloud unless you turn that on.")
                .fixedSize(horizontal: false, vertical: true)

            PermissionStep(
                title: "Accessibility",
                reason: "Lets Glide read the text before your cursor and place a suggestion at the cursor.",
                granted: permissions.accessibilityGranted,
                request: { PermissionStatus.requestAccessibility() },
                openSettings: { PermissionStatus.openSettings(.accessibility) }
            )

            PermissionStep(
                title: "Input Monitoring",
                reason: "Lets Glide see the Tab key. Tab is accepted only while a suggestion is showing. Every other key passes through unchanged.",
                granted: permissions.inputMonitoringGranted,
                request: { PermissionStatus.requestInputMonitoring() },
                openSettings: { PermissionStatus.openSettings(.inputMonitoring) }
            )

            Text(bothGranted
                 ? "Glide is ready. Turn it on from the Glide menu bar item."
                 : "Glide does nothing until both permissions are granted. This page updates automatically. On newer macOS versions, System Settings may group these switches differently, so enable what Glide asks for.")
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            HStack {
                Spacer()
                Button("Done", action: onDone)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(24)
        .frame(width: 560)
    }
}

private struct PermissionStep: View {
    let title: String
    let reason: String
    let granted: Bool
    let request: () -> Void
    let openSettings: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: granted ? "checkmark.circle.fill" : "circle")
                .font(.title2)
                .foregroundStyle(granted ? Color.green : Color.secondary)
                .accessibilityLabel(granted ? "Granted" : "Not granted")

            VStack(alignment: .leading, spacing: 4) {
                Text(title)
                    .font(.headline)
                Text(reason)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Spacer()

            if !granted {
                VStack(alignment: .trailing, spacing: 6) {
                    Button("Request Access", action: request)
                    Button("Open System Settings", action: openSettings)
                }
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 8).fill(Color.secondary.opacity(0.08)))
    }
}

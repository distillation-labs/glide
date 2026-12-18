import SwiftUI

/// The disclosure shown before cloud completions are turned on (SPEC section 2, rule 4).
struct CloudDisclosureSheet: View {
    let disclosure: CloudDisclosure
    let onCancel: () -> Void
    let onTurnOn: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Turn on cloud completions?")
                .font(.title3.bold())

            DisclosureItem(title: "Apps", text: disclosure.appsSummary)
            DisclosureItem(title: "Text sent", text: disclosure.textSummary)
            DisclosureItem(title: "Provider", text: disclosure.providerSummary)
            DisclosureItem(title: "Retention", text: disclosure.retentionSummary)

            Text("You can turn cloud off at any time from the Cloud menu or this tab.")
                .font(.callout)
                .foregroundStyle(.secondary)

            HStack {
                Spacer()
                Button("Cancel", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("Turn On Cloud", action: onTurnOn)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(24)
        .frame(width: 500)
    }
}

private struct DisclosureItem: View {
    let title: String
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.headline)
            Text(text)
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

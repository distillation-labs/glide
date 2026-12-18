//! Draws muted ghost text just right of the caret in a non-activating, click-through panel.

import AppKit
import GlideCore

/// `GhostRenderer` backed by a borderless, non-activating NSPanel. Calls may come from any thread; work
/// is queued to the main queue in call order. A nil caret rect hides the ghost rather than guessing a position.
public final class CaretGhostRenderer: GhostRenderer {
    private static let minimumFontSize: CGFloat = 10
    private static let maximumFontSize: CGFloat = 24
    private static let horizontalInset: CGFloat = 1

    private var panel: GhostPanel?
    private var label: NSTextField?

    public init() {}

    public func show(_ text: String, at rect: CGRect?) {
        DispatchQueue.main.async { [self] in
            guard let rect, !text.isEmpty else {
                hideOnMain()
                return
            }
            present(text, at: rect)
        }
    }

    public func hide() {
        DispatchQueue.main.async { [self] in
            hideOnMain()
        }
    }

    private func present(_ text: String, at rect: CGRect) {
        if panel == nil {
            makePanel()
        }
        guard let panel, let label else {
            return
        }
        let fontSize = min(max(rect.height / 1.25, Self.minimumFontSize), Self.maximumFontSize)
        label.font = NSFont.systemFont(ofSize: fontSize)
        label.stringValue = text
        label.sizeToFit()
        let textSize = label.intrinsicContentSize
        let size = CGSize(width: ceil(textSize.width) + 2, height: ceil(max(rect.height, textSize.height)))
        let origin = CGPoint(x: rect.maxX + Self.horizontalInset, y: rect.midY - size.height / 2)
        label.frame = CGRect(origin: .zero, size: size)
        panel.setFrame(CGRect(origin: origin, size: size), display: true)
        panel.orderFrontRegardless()
    }

    private func hideOnMain() {
        panel?.orderOut(nil)
    }

    private func makePanel() {
        let panel = GhostPanel(
            contentRect: .zero,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.level = .floating
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient, .ignoresCycle]

        let label = NSTextField(labelWithString: "")
        label.textColor = .secondaryLabelColor
        label.lineBreakMode = .byClipping
        label.isBordered = false
        label.drawsBackground = false
        label.maximumNumberOfLines = 1
        panel.contentView?.addSubview(label)

        self.panel = panel
        self.label = label
    }
}

private final class GhostPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

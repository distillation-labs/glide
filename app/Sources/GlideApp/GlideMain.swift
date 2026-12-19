import AppKit

/// Process entry point. Runs Glide as a menu bar (accessory) app with no Dock icon.
@main
@MainActor
enum GlideMain {
    static func main() {
        let application = NSApplication.shared
        application.setActivationPolicy(.accessory)
        let delegate = AppDelegate()
        application.delegate = delegate
        application.run()
    }
}

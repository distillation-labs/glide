import AppKit

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var controller: AppController?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let controller = AppController(
            settings: AppSettings(),
            engine: GlideEngineAdapter(),
            keys: KeychainKeyStore()
        )
        controller.start()
        self.controller = controller
    }

    /// Menu bar apps keep running when their windows close.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }
}

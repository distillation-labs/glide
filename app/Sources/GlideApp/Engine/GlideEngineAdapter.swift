//! The engine adapter: connects the feature modules to the app shell (SPEC sections 2, 7, 8).
//!
//! Every privacy gate is checked here, before a module is called:
//! - Glide must be enabled and secure input must be off before anything is read, sent, or inserted.
//! - The frontmost app must be allowlisted before the focused field is read.
//! - `SecurityPolicy.mayRead` decides the read, inside the reader, before `AXValue` is touched.
//! - Cloud is used only when cloud is on, the field is allowlisted, and the field is not secure.
//! - Tab is consumed only for a visible suggestion, and the field must still match that suggestion when it is inserted.
//! - Word boundaries are never consumed. Autocorrect runs after the boundary is in the field and only inserts
//!   when the word still matches.

import AppKit
import GlideAX
import GlideCloud
import GlideCore
import GlideOverlay
import GlideTap

/// Source of autocorrect candidates. `SpellingSuggestionSource` conforms. Tests supply fakes.
protocol SpellingCandidateSource: AnyObject {
    func candidates(for word: String) -> [String]
}

extension SpellingSuggestionSource: SpellingCandidateSource {}

@MainActor
final class GlideEngineAdapter: GlideEngine {
    typealias Scheduler = (TimeInterval, @escaping @MainActor () -> Void) -> Void

    /// Gives the target app time to process a key before its field is read.
    static let refreshDelay: TimeInterval = 0.03
    /// Autocorrect reads the field after the boundary is inserted. It tries again once if the boundary is not visible yet.
    static let autocorrectDelays: [TimeInterval] = [0.04, 0.12]
    /// Focus changes (app switch or click) can move the caret, so the field is read after a short settle time.
    static let focusSettleDelay: TimeInterval = 0.1

    let cloudActivity = CloudActivityMonitor()
    var isConnected: Bool { true }

    private let gate: EngineGate
    private let reader: FocusedTextReader
    private let inserter: TextInserter
    private let spelling: SpellingCandidateSource
    let controller: SuggestionController
    let router: EngineKeyRouter
    private let cloud: CloudCompletionChain
    private let events = EngineEventSink()
    private let permissionsGranted: () -> Bool
    private let frontmostBundleID: () -> String?
    private let schedule: Scheduler
    private let monitorsSystemEvents: Bool

    private var configuration: EngineConfiguration?
    private var appliedPolicy: SecurityPolicy?
    private var lastField: FieldSnapshot?
    private(set) var keyTap: KeyTap?
    private var appObserver: NSObjectProtocol?
    private var mouseMonitor: Any?

    /// - Parameters:
    ///   - tier0: Local predictor. Defaults to the bundled table.
    ///   - cloudProviders: Tier-1 providers. Defaults to the Keychain-backed OpenAI and Anthropic providers.
    ///   - debounce: Delay before a cloud request is sent.
    ///   - makeReader: Builds the field reader from the engine's read gate.
    ///   - inserter, renderer, spelling: Platform seams. Defaults are the GlideAX, GlideOverlay, and spellchecker types.
    ///   - permissionsGranted: Accessibility and Input Monitoring both granted. The key tap starts only then.
    ///   - frontmostBundleID: Bundle ID of the frontmost app. Checked before any field read.
    ///   - secureInput: System-wide secure keyboard entry. Suspends everything while true.
    ///   - schedule: Runs work on the main actor after a delay.
    ///   - monitorsSystemEvents: Installs app-switch and click observers while enabled. Tests turn this off.
    init(
        tier0: Tier0Predictor = .bundled,
        cloudProviders: CloudProviders = .keychain(),
        debounce: TimeInterval = SuggestionController.defaultDebounce,
        makeReader: (@escaping FocusedElementReader.ReadGate) -> FocusedTextReader = { FocusedElementReader(mayRead: $0) },
        inserter: TextInserter = AccessibilityTextInserter(),
        renderer: GhostRenderer = CaretGhostRenderer(),
        spelling: SpellingCandidateSource = SpellingSuggestionSource(),
        permissionsGranted: @escaping () -> Bool = {
            AccessibilityPermission.isTrusted && InputMonitoringPermission.isGranted
        },
        frontmostBundleID: @escaping () -> String? = {
            NSWorkspace.shared.frontmostApplication?.bundleIdentifier
        },
        secureInput: @escaping @Sendable () -> Bool = { AccessibilityPermission.isSecureInputEnabled },
        schedule: @escaping Scheduler = GlideEngineAdapter.scheduleOnMain,
        monitorsSystemEvents: Bool = true
    ) {
        let gate = EngineGate(secureInput: secureInput)
        let tracker = CloudRequestTracker(monitor: cloudActivity)
        let cloud = CloudCompletionChain(providers: cloudProviders, gate: gate, tracker: tracker)
        let events = self.events
        let controller = SuggestionController(
            tier0: tier0,
            cloud: cloud,
            policy: gate.policy(),
            renderer: renderer,
            debounce: debounce,
            presentationQueue: .main,
            onAccept: { suffix in events.post(.accept(suffix)) }
        )

        self.gate = gate
        self.reader = makeReader { bundleID, role, subrole in
            gate.mayRead(bundleID: bundleID, role: role, subrole: subrole)
        }
        self.inserter = inserter
        self.spelling = spelling
        self.controller = controller
        self.router = EngineKeyRouter(controller: controller, gate: gate, events: events)
        self.permissionsGranted = permissionsGranted
        self.frontmostBundleID = frontmostBundleID
        self.schedule = schedule
        self.monitorsSystemEvents = monitorsSystemEvents
        self.cloud = cloud

        events.install { [weak self] event in
            self?.handle(event)
        }
    }

    /// Applies the settings. Called on every settings change and on permission changes.
    func apply(_ configuration: EngineConfiguration) {
        self.configuration = configuration
        gate.apply(configuration)
        cloud.setPrimary(configuration.primaryProvider)
        syncPolicy()
        syncKeyTap()
        syncSystemMonitors()
        if configuration.enabled {
            refresh()
        } else {
            clearField()
        }
    }

    /// Runs a key-tap event on the main actor. Events arrive in the order the tap saw them.
    private func handle(_ event: EngineEvent) {
        switch event {
        case .keyPassed:
            scheduleRefresh(after: Self.refreshDelay)
        case .wordBoundary:
            scheduleAutocorrect(attempt: 0)
        case .accept(let suffix):
            accept(suffix)
        }
    }

    // MARK: - Policy and tap

    /// Pushes the policy to the controller only when it changed. A controller update restarts cloud work, so it is
    /// not repeated for every key.
    private func syncPolicy() {
        let policy = gate.policy()
        guard policy != appliedPolicy else {
            return
        }
        appliedPolicy = policy
        controller.updatePolicy(policy)
    }

    /// Starts the key tap while Glide is enabled and both permissions are granted. Otherwise stops it, which ends its
    /// thread. The tap is kept in `keyTap` until then.
    private func syncKeyTap() {
        guard let configuration, configuration.enabled, permissionsGranted() else {
            keyTap?.stop()
            keyTap = nil
            return
        }
        guard keyTap == nil else {
            return
        }
        let tap = KeyTap(handler: router)
        do {
            try tap.start()
            keyTap = tap
        } catch {
            keyTap = nil
        }
    }

    private func syncSystemMonitors() {
        guard monitorsSystemEvents else {
            return
        }
        let shouldMonitor = configuration?.enabled == true
        if shouldMonitor, appObserver == nil {
            let center = NSWorkspace.shared.notificationCenter
            appObserver = center.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                Task { @MainActor in self?.focusChanged() }
            }
            mouseMonitor = NSEvent.addGlobalMonitorForEvents(
                matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]
            ) { [weak self] _ in
                Task { @MainActor in self?.focusChanged() }
            }
        } else if !shouldMonitor, let appObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(appObserver)
            self.appObserver = nil
            if let mouseMonitor {
                NSEvent.removeMonitor(mouseMonitor)
            }
            mouseMonitor = nil
        }
    }

    // MARK: - Reading the field

    /// Re-reads the focused field and updates the controller. Runs on the main actor.
    private func refresh() {
        syncPolicy()
        let field = readAllowedField()
        lastField = field
        gate.setCurrentField(field)
        controller.onFieldChanged(field)
    }

    /// The focused field, but only when Glide may read it now. The kill switch, secure input, and the frontmost app
    /// are checked before any Accessibility call. The reader then applies the field-level gate.
    private func readAllowedField() -> FieldSnapshot? {
        guard let bundleID = frontmostBundleID(), gate.mayReadApp(bundleID) else {
            return nil
        }
        guard let field = reader.snapshot(), gate.allowsSuggestions(field) else {
            return nil
        }
        return field
    }

    private func clearField() {
        lastField = nil
        gate.setCurrentField(nil)
        controller.cancel()
    }

    private func focusChanged() {
        guard configuration?.enabled == true else {
            return
        }
        clearField()
        scheduleRefresh(after: Self.focusSettleDelay)
    }

    private func scheduleRefresh(after delay: TimeInterval) {
        schedule(delay) { [weak self] in
            self?.refresh()
        }
    }

    // MARK: - Accepting a suggestion

    /// Inserts the suffix of a visible suggestion. Runs on the main actor, after Tab was consumed on the tap thread.
    /// The field is re-read first. If its text no longer matches the text the suggestion was made for, nothing is
    /// inserted. The Tab is already consumed in that case, which is a known gap (see the shell README).
    private func accept(_ suffix: String) {
        guard let expected = lastField, let current = readAllowedField(), EngineRules.isSameField(expected, current) else {
            scheduleRefresh(after: Self.refreshDelay)
            return
        }
        inserter.insert(suffix, replacingLast: 0)
        scheduleRefresh(after: Self.refreshDelay)
    }

    // MARK: - Autocorrect

    private func scheduleAutocorrect(attempt: Int) {
        schedule(Self.autocorrectDelays[attempt]) { [weak self] in
            self?.autocorrect(attempt: attempt)
        }
    }

    /// Corrects the word before a boundary the user typed. The boundary is in the field by now. When it is not yet
    /// visible, the field is read again once. Nothing is inserted unless the policy validates the correction.
    private func autocorrect(attempt: Int) {
        syncPolicy()
        guard let field = readAllowedField(), gate.allowsAutocorrect(field) else {
            return
        }
        guard let boundary = EngineRules.trailingBoundary(in: field.prefix) else {
            if attempt + 1 < Self.autocorrectDelays.count {
                scheduleAutocorrect(attempt: attempt + 1)
            }
            return
        }
        let before = String(field.prefix.dropLast())
        let spelling = self.spelling
        guard let edit = EngineRules.autocorrectEdit(before: before, boundary: boundary, candidates: { spelling.candidates(for: $0) }) else {
            return
        }
        if inserter.insert(edit.text, replacingLast: edit.replacingLast) {
            scheduleRefresh(after: Self.refreshDelay)
        }
    }

    // MARK: - Scheduling

    nonisolated static func scheduleOnMain(after delay: TimeInterval, _ work: @escaping @MainActor () -> Void) {
        Task { @MainActor in
            if delay > 0 {
                try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
            }
            work()
        }
    }
}

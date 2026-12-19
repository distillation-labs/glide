import CoreGraphics
import Foundation
import GlideCore
import XCTest
@testable import GlideApp

/// A lock-protected value that closures can read and write from any thread.
final class Box<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Value

    init(_ value: Value) {
        stored = value
    }

    var value: Value {
        get {
            lock.lock()
            defer { lock.unlock() }
            return stored
        }
        set {
            lock.lock()
            stored = newValue
            lock.unlock()
        }
    }
}

/// The text of one focused field. The fake reader and fake inserter both act on it, as a real field would.
final class FakeDocument: @unchecked Sendable {
    private let lock = NSLock()
    private var prefix: String
    private var isSecure: Bool
    private var bundleID: String
    private var inserted: [(text: String, replacing: Int)] = []
    private var reads = 0

    init(prefix: String = "", bundleID: String = EngineHarness.editorBundleID, isSecure: Bool = false) {
        self.prefix = prefix
        self.bundleID = bundleID
        self.isSecure = isSecure
    }

    func type(_ text: String) {
        locked { prefix += text }
    }

    func setPrefix(_ text: String) {
        locked { prefix = text }
    }

    func setSecure(_ value: Bool) {
        locked { isSecure = value }
    }

    var insertions: [(text: String, replacing: Int)] {
        locked { inserted }
    }

    var readCount: Int {
        locked { reads }
    }

    var currentPrefix: String {
        locked { prefix }
    }

    func snapshot() -> FieldSnapshot {
        locked {
            reads += 1
            return FieldSnapshot(bundleID: bundleID, prefix: prefix, caretRect: nil, isSecure: isSecure)
        }
    }

    func insert(_ text: String, replacing count: Int) {
        locked {
            inserted.append((text, count))
            let units = prefix.utf16
            let keep = units.count - count
            prefix = String(decoding: Array(units.prefix(keep)), as: UTF16.self) + text
        }
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }
}

final class FakeReader: FocusedTextReader, @unchecked Sendable {
    let document: FakeDocument

    init(document: FakeDocument) {
        self.document = document
    }

    func snapshot() -> FieldSnapshot? {
        document.snapshot()
    }
}

final class FakeInserter: TextInserter, @unchecked Sendable {
    let document: FakeDocument

    init(document: FakeDocument) {
        self.document = document
    }

    @discardableResult
    func insert(_ text: String, replacingLast count: Int) -> Bool {
        document.insert(text, replacing: count)
        return true
    }
}

final class FakeRenderer: GhostRenderer, @unchecked Sendable {
    private let lock = NSLock()
    private var recorded: [String] = []

    var shown: [String] {
        lock.lock()
        defer { lock.unlock() }
        return recorded
    }

    func show(_ text: String, at rect: CGRect?) {
        lock.lock()
        recorded.append(text)
        lock.unlock()
    }

    func hide() {}
}

final class FakeSpelling: SpellingCandidateSource, @unchecked Sendable {
    private let lock = NSLock()
    private var table: [String: [String]] = [:]

    func set(_ word: String, _ candidates: [String]) {
        lock.lock()
        table[word] = candidates
        lock.unlock()
    }

    func candidates(for word: String) -> [String] {
        lock.lock()
        defer { lock.unlock() }
        return table[word] ?? []
    }
}

/// A cloud provider that records each prefix it receives and answers with `handler`.
final class StubCloud: CompletionProvider, @unchecked Sendable {
    let id: String
    private let handler: @Sendable (String) async throws -> String
    private let lock = NSLock()
    private var received: [String] = []

    init(id: String, handler: @escaping @Sendable (String) async throws -> String = { _ in "" }) {
        self.id = id
        self.handler = handler
    }

    var prefixes: [String] {
        lock.lock()
        defer { lock.unlock() }
        return received
    }

    func complete(prefix: String, maxOutputTokens: Int) async throws -> String {
        lock.lock()
        received.append(prefix)
        lock.unlock()
        return try await handler(prefix)
    }
}

/// Work the adapter asks to run later. Tests run it explicitly, so timing is deterministic.
final class ScheduledWork: @unchecked Sendable {
    private let lock = NSLock()
    private var pending: [@MainActor () -> Void] = []

    func add(_ work: @escaping @MainActor () -> Void) {
        lock.lock()
        pending.append(work)
        lock.unlock()
    }

    func takeAll() -> [@MainActor () -> Void] {
        lock.lock()
        defer { lock.unlock() }
        let work = pending
        pending = []
        return work
    }
}

/// Builds an adapter over fakes, with a controllable clock, front app, and secure-input flag.
@MainActor
final class EngineHarness {
    nonisolated static let editorBundleID = "com.example.editor"
    nonisolated static let otherBundleID = "com.example.other"

    let document: FakeDocument
    let inserter: FakeInserter
    let renderer = FakeRenderer()
    let spelling = FakeSpelling()
    let openAI: StubCloud
    let anthropic: StubCloud
    let adapter: GlideEngineAdapter
    let frontmost = Box<String?>(EngineHarness.editorBundleID)
    let secure = Box(false)
    let scheduled = ScheduledWork()

    init(
        prefix: String = "",
        tier0Table: Tier0Table = EngineHarness.testTable,
        openAI: StubCloud = StubCloud(id: "openai"),
        anthropic: StubCloud = StubCloud(id: "anthropic"),
        permissionsGranted: Bool = false
    ) {
        let document = FakeDocument(prefix: prefix)
        self.document = document
        self.inserter = FakeInserter(document: document)
        self.openAI = openAI
        self.anthropic = anthropic
        let frontmost = self.frontmost
        let secure = self.secure
        let scheduled = self.scheduled
        let reader = FakeReader(document: document)
        let inserter = self.inserter
        let renderer = self.renderer
        let spelling = self.spelling
        adapter = GlideEngineAdapter(
            tier0: Tier0Predictor(table: tier0Table),
            cloudProviders: CloudProviders(openAI: openAI, anthropic: anthropic),
            debounce: 0,
            makeReader: { _ in reader },
            inserter: inserter,
            renderer: renderer,
            spelling: spelling,
            permissionsGranted: { permissionsGranted },
            frontmostBundleID: { frontmost.value },
            secureInput: { secure.value },
            schedule: { _, work in scheduled.add(work) },
            monitorsSystemEvents: false
        )
    }

    nonisolated static let testTable = Tier0Table(
        version: 1,
        source: "test",
        minCount: 5,
        unigrams: ["hello": 10, "help": 8, "world": 9],
        bigrams: ["hello": ["world": 12]]
    )

    nonisolated static func configuration(
        enabled: Bool = true,
        autocorrect: Bool = true,
        allowed: [String] = [EngineHarness.editorBundleID],
        cloud: Bool = false,
        primary: CloudProviderChoice = .openAI
    ) -> EngineConfiguration {
        EngineConfiguration(
            enabled: enabled,
            autocorrect: autocorrect,
            allowedBundleIDs: allowed,
            cloudEnabled: cloud,
            primaryProvider: primary
        )
    }

    /// Lets queued main-actor events run and then runs the work they scheduled. Event delivery is a Task, so a few
    /// yields are enough. No sleeps, and the schedule is fully controlled by the test.
    func pump(rounds: Int = 20) async {
        for _ in 0..<rounds {
            await Task.yield()
            for item in scheduled.takeAll() {
                item()
            }
        }
    }

    /// Pumps until `condition` holds or the timeout passes. For work that runs on other threads (cloud tasks).
    func waitUntil(timeout: TimeInterval = 2, _ condition: () -> Bool) async -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            await pump(rounds: 2)
            if condition() {
                return true
            }
            try? await Task.sleep(nanoseconds: 5_000_000)
        }
        return condition()
    }
}

import XCTest
@testable import GlideCloud

final class KeychainAPIKeyStoreTests: XCTestCase {
    private var service = ""
    private var store: KeychainAPIKeyStore!

    override func setUp() {
        super.setUp()
        service = "app.glide.cloud.tests.\(UUID().uuidString)"
        store = KeychainAPIKeyStore(service: service)
    }

    override func tearDown() {
        for account in CloudKeyAccount.allCases {
            try? store.removeAPIKey(for: account)
        }
        super.tearDown()
    }

    func testDefaultServiceName() {
        XCTAssertEqual(KeychainAPIKeyStore.defaultService, "app.glide.cloud")
    }

    func testMissingKeyReadsAsNil() {
        XCTAssertNil(store.apiKey(for: .openAI))
    }

    func testRoundTripPerAccount() throws {
        try store.setAPIKey("sk-openai-value", for: .openAI)
        try store.setAPIKey("sk-ant-value", for: .anthropic)
        XCTAssertEqual(store.apiKey(for: .openAI), "sk-openai-value")
        XCTAssertEqual(store.apiKey(for: .anthropic), "sk-ant-value")
    }

    func testSetOverwritesExistingKey() throws {
        try store.setAPIKey("first", for: .openAI)
        try store.setAPIKey("second", for: .openAI)
        XCTAssertEqual(store.apiKey(for: .openAI), "second")
    }

    func testEmptyKeyRemovesStoredKey() throws {
        try store.setAPIKey("sk-value", for: .openAI)
        try store.setAPIKey("", for: .openAI)
        XCTAssertNil(store.apiKey(for: .openAI))
    }

    func testRemoveIsIdempotent() throws {
        try store.removeAPIKey(for: .anthropic)
        try store.setAPIKey("sk-ant", for: .anthropic)
        try store.removeAPIKey(for: .anthropic)
        XCTAssertNil(store.apiKey(for: .anthropic))
        try store.removeAPIKey(for: .anthropic)
    }

    func testAccountRawValuesAreStable() {
        XCTAssertEqual(CloudKeyAccount.openAI.rawValue, "openai")
        XCTAssertEqual(CloudKeyAccount.anthropic.rawValue, "anthropic")
    }
}

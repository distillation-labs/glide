# GlideCloud

Tier-1 cloud completion (spec sections 2, 4, 6). Depends only on `GlideCore`. This is the only module that
makes network calls, and the only user of `URLSession`.

## Public API

- `CompletionProvider` conformances (protocol defined in GlideCore section 4):
  - `OpenAIProvider` (`id == "openai"`): `POST https://api.openai.com/v1/responses`, `store: false`,
    `temperature: 0`, `max_output_tokens`, `Authorization: Bearer`.
  - `AnthropicProvider` (`id == "anthropic"`): `POST https://api.anthropic.com/v1/messages`,
    `x-api-key`, `anthropic-version: 2023-06-01`, `temperature: 0`, `max_tokens`, `stop_sequences: ["\n"]`.
  - Both take `apiKey: () -> String?`, or `keyStore: any APIKeyStore`. Each takes optional `model`,
    `session`, and `timeout` (default 2 s).
- `OpenAIModel.default` (`"gpt-6-luna"`) and `AnthropicModel.default` (`"claude-haiku-5-5"`).
  **Both are unverified** and must be checked against the provider model lists before release.
- `FallbackCompletionProvider(providers:)`: an ordered chain that returns `nil` when empty. It falls back
  to the next provider only on auth failures and 5xx errors. Content errors (4xx), rate limits, network
  errors, and cancellation never fall back.
- `CloudError` / `CloudErrorClass` (`.auth`, `.rateLimit`, `.network`, `.other`): classified failures with
  an optional HTTP status. Descriptions never include prompt or response text. `permitsFallback` gives the
  chain's rule.
- `APIKeyStore` protocol and `KeychainAPIKeyStore` (service `app.glide.cloud`, one generic-password item
  per `CloudKeyAccount` `.openAI` / `.anthropic`, `WhenUnlockedThisDeviceOnly`). An empty key removes the
  item. Errors carry only the `OSStatus`.
- `CloudTransport.completionTimeout` (2 s) and `CloudTransport.makeSession()` (ephemeral session, no
  cache, no cookies).

## Behavior

- Empty prefix: returns `""` without a network call. Missing or empty key: throws `.auth` without a
  network call.
- Only the last 256 UTF-8 bytes of the prefix are sent (moved forward to a scalar boundary). The core
  bounds the prefix too. This is a second, transport-level guard.
- The output is cut at the first CR or LF. `max_output_tokens` / `max_tokens` is clamped to 1...16.
- The 2 s deadline races the request. Expiry throws `.network`. Caller cancellation throws
  `CancellationError`.
- Keys are read on every call, so Keychain changes apply immediately. Keys are not logged and not kept.

## Known gaps

- The OpenAI Responses API has no `stop` parameter. Newline stopping is client-side only.
- Model ids, the `temperature: 0` parameter (some newer models reject it), and the instruction text are
  unverified against live APIs.
- Gating (cloud on, app allowlisted, secure field) is not enforced here. The engine adapter (`GlideApp`,
  `CloudCompletionChain`) checks all three at send time, before any call reaches a provider.
- The Keychain item ACL may prompt after re-signing or ad-hoc builds. Not verified on a signed build.
- Tests use URLProtocol mocks. Nothing hits the network. The Keychain tests use a throwaway service name
  and remove their items.

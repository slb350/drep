//! The LLM client.
//!
//! One boundary: `LlmClient::complete_json` takes a system prompt and a user
//! payload, sends them to the configured OpenAI-compatible endpoint, and
//! returns the JSON value the model produced. Cache and concurrency limiting
//! live above this single-provider request boundary.
//!
//! ## What is deliberately delegated to the SDK
//!
//! - **Streaming.** `open-agent-sdk` parses the SSE stream; drep concatenates
//!   the `ContentBlock::Text` blocks it emits and ignores the rest. Since
//!   0.10.0 those blocks are *fragments* - one event per delta, delivered
//!   while the stream is open, where 0.9.x emitted the whole response as a
//!   single block at the end. The types are identical either way, so nothing
//!   here failed to compile and nothing here changed: the join in
//!   `run_one_query` is what makes the assembled text independent of where
//!   the deltas fall. Reading one block as the whole answer would now return a
//!   prefix, and `src/llm/client/tests/streaming.rs` is what would notice.
//! - **Transport retry.** `retry_with_backoff_conditional` decides per error
//!   whether to retry (5xx, timeout, stream error) or fail fast (4xx, config
//!   errors). drep adds no retry layer on top.
//!
//! ## What this module owns
//!
//! - **Parse retry.** The same prompt truncates the same way, so a parse
//!   failure does NOT retry. The retry closure returns `Ok(None)` for an
//!   unparseable body; the SDK's retry sees `Ok(...)` and stops.
//! - **Attempt count floor.** `LlmConfig::max_retries` may be 0, but a
//!   "zero attempts loop" would skip the request and report a bogus "no
//!   exception was captured". The floor is 1.
//! - **`max_tokens` pass-through.** The configured cap is forwarded only when
//!   the user set one. open-agent-sdk 0.7.0 omits the field entirely otherwise,
//!   so "unset" means the server decides - which is what a 256k-1M context
//!   model needs. (Before 0.7.0 the builder substituted 4096 and truncated
//!   reasoning models mid-thought; drep passed a large sentinel to work around
//!   it. That workaround is gone.)

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use open_agent::retry::{RetryConfig, retry_with_backoff_conditional};
use open_agent::{AgentOptions, ApiProtocol, ContentBlock, FinishReason, Message};

use crate::config::LlmConfig;
use crate::llm::error::LlmError;
use crate::llm::json_parsing::{Extracted, extract_json};
use crate::text::excerpt;

/// How much of a model response reaches an error message.
///
/// Generous: unlike a URL, the useful signal in a refusal or a prose preamble
/// is often a sentence or two in.
const RESPONSE_EXCERPT_MAX: usize = 200;

/// How much of a transport error reaches the report.
///
/// For an HTTP failure the SDK's error carries the endpoint's whole response
/// body, read without a bound, and that text is the endpoint's rather than
/// drep's. 400 matches what the Codex backend keeps of its own reported error,
/// so the two backends' failure blocks read alike.
const TRANSPORT_EXCERPT_MAX: usize = 400;

/// A configured LLM client ready to issue requests.
///
/// Built once per process from `LlmConfig`; `complete_json` is the only
/// entry point the analyzer uses.
///
/// Fields are `pub(crate)` so the test submodules can construct clients
/// with a non-default retry config (the production default sleeps 1s
/// between attempts, which would make the retry tests take seconds). They
/// are not part of the public API.
pub struct LlmClient {
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) api_key: String,
    /// The wire protocol this endpoint speaks. Selects the request path, the auth
    /// header, the body shape and the streaming vocabulary together - the SDK
    /// resolves all four from this one value.
    pub(crate) protocol: ApiProtocol,
    /// `None` sends no `temperature` at all. Two of the four models drep ships a
    /// preset for reject the parameter outright, and a 400 neither fails over nor
    /// retries, so "omit it" had to be expressible rather than approximated by a
    /// low value.
    pub(crate) temperature: Option<f32>,
    /// `None` means "no ceiling": since open-agent-sdk 0.7.0 an unset
    /// `max_tokens` is omitted from the request entirely and the server decides.
    /// Before 0.7.0 the builder substituted 4096, which truncated reasoning
    /// models mid-thought, and drep had to pass a large sentinel instead.
    pub(crate) max_tokens: Option<u32>,
    pub(crate) timeout_secs: u64,
    /// Exactly the headers this client sends, default included.
    ///
    /// The effective set rather than the configured one, resolved once in
    /// [`crate::config::effective_headers`]. Applying the default inside the
    /// request instead left three readers disagreeing about the same question:
    /// a config naming one header printed one here and in `doctor` while the
    /// request carried two, and a config naming none printed an empty set while
    /// the request still carried a `User-Agent`. That is the divergence
    /// `auth::source_of` exists to prevent one module over.
    pub(crate) headers: BTreeMap<String, String>,
    /// Precomputed because every reviewed file asks for the same provider's
    /// cache identity. It may depend on credential-bearing header values, so it
    /// is deliberately omitted from `Debug`.
    request_identity: String,
    pub(crate) retry_config: RetryConfig,
    /// Reusable SDK clients holding persistent `reqwest::Client` connection
    /// and TLS pools across files. Clients return to the pool only after a
    /// clean stream EOF with conversation history cleared, so errors and
    /// cancelled futures never leak state across requests.
    pool: Mutex<Vec<open_agent::Client>>,
}

/// Hand-written so the API key cannot reach a log.
///
/// A derived `Debug` prints every field, so any `{:?}`, `dbg!` or tracing line
/// touching the client would emit a live credential. The base URL is one too
/// when it carries `user:password@`, so it prints through
/// [`crate::auth::display_endpoint`].
impl std::fmt::Debug for LlmClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmClient")
            .field("base_url", &crate::auth::display_endpoint(&self.base_url))
            .field("model", &self.model)
            .field("api_key", &"<redacted>")
            .field("protocol", &self.protocol.as_str())
            .field("temperature", &self.temperature)
            .field("max_tokens", &self.max_tokens)
            .field("timeout_secs", &self.timeout_secs)
            // Names only, spelled exactly as `LlmConfig`'s `Debug` spells it. A
            // header value is as likely to be a credential as `api_key` is, and
            // this impl exists precisely so no `{:?}` emits one.
            .field(
                "headers",
                &self.headers.keys().map(String::as_str).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl LlmClient {
    /// The model this client asks for.
    ///
    /// An accessor rather than a second copy on the caller: the cache key is
    /// computed from the model, and a struct holding its own `model` string is
    /// exactly what lets a request go to one model while the key names
    /// another.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The base URL this client talks to. For display - `doctor` and the
    /// failover report name the endpoint a provider used.
    pub fn endpoint(&self) -> &str {
        &self.base_url
    }

    /// The sampling temperature, or `None` when none is sent. Part of the cache
    /// key, for the same reason [`Self::model`] is - and `None` has to key
    /// differently from any value, because the answers genuinely differ.
    pub fn temperature(&self) -> Option<f32> {
        self.temperature
    }

    /// Every HTTP request option that can change the answer while the endpoint
    /// and model stay the same.
    ///
    /// Header names are canonicalised to lower case because HTTP compares them
    /// case-insensitively. Values remain exact: an arbitrary header can select a
    /// tenant, model route or feature variant, and drep cannot infer from its
    /// name whether changing it changes the answer. The returned digest is fed
    /// into the cache hash and is never logged.
    pub fn request_identity(&self) -> &str {
        &self.request_identity
    }

    /// The wire protocol this client speaks. For display, and for the cache key:
    /// the same model at the same endpoint over two protocols is two requests.
    pub fn protocol(&self) -> ApiProtocol {
        self.protocol
    }

    /// Build a client from a validated `LlmConfig`.
    ///
    /// Returns [`LlmError::NotConfigured`] when the config does not name an
    /// endpoint, a model, or has `enabled = false`. We do not default an
    /// endpoint - "LLM was disabled" and "LLM is enabled but misconfigured"
    /// are both fatal here, and inventing a value would mask a broken
    /// install.
    pub fn new(cfg: &LlmConfig) -> Result<Self, LlmError> {
        if !cfg.enabled {
            return Err(LlmError::NotConfigured(
                "LLM is disabled in config (set `enabled = true`)".to_string(),
            ));
        }
        let endpoint = cfg.endpoint.clone().ok_or_else(|| {
            LlmError::NotConfigured("LLM endpoint is not set in config".to_string())
        })?;
        let model = cfg
            .model
            .clone()
            .ok_or_else(|| LlmError::NotConfigured("LLM model is not set in config".to_string()))?;

        // The SDK deliberately omits protocol authentication for an empty key.
        // This is what lets a gateway authenticate entirely through a custom
        // header rather than receiving a fabricated `Bearer not-needed` or
        // `x-api-key: not-needed` beside its real credential.
        let api_key = cfg.api_key.clone().unwrap_or_default();
        // The SDK encodes the key with `HeaderValue::from_str` on every request
        // and reports a refusal as a status-less error, which drep classifies
        // as `Transport`: the chain would fail over and route around a key the
        // user mistyped, where the endpoint's own 401 stops it. Checked here
        // with the same conversion, so the refusal is a configuration error
        // naming the field. The key itself is never quoted.
        if reqwest::header::HeaderValue::from_str(&api_key).is_err() {
            return Err(LlmError::NotConfigured(
                "api_key contains a character that cannot be sent in an HTTP header \
                 (only visible ASCII and spaces are allowed)"
                    .to_string(),
            ));
        }

        // `config::load` already rejected an unknown name, so this cannot fail for a
        // config that came through the loader. It is re-checked rather than unwrapped
        // because `LlmClient::new` is also reachable from tests that build an
        // `LlmConfig` directly, and a silent default here would post
        // chat-completions bytes to a `/messages` endpoint.
        let protocol = crate::config::parse_protocol(cfg.protocol.as_deref()).ok_or_else(|| {
            LlmError::NotConfigured(format!(
                "unknown protocol `{}`; expected `openai` or `anthropic`",
                cfg.protocol.as_deref().unwrap_or_default()
            ))
        })?;

        // max_retries is a total attempt count; the floor is 1 so a config of
        // 0 still performs exactly one attempt. See the spec's note on the
        // bogus "no exception was captured" failure.
        let max_attempts = cfg.max_retries.max(1);

        let headers = crate::config::effective_headers(&cfg.headers);
        let request_identity = build_request_identity(protocol, cfg.max_tokens, &headers)?;

        Ok(LlmClient {
            base_url: endpoint,
            model,
            api_key,
            protocol,
            temperature: cfg.temperature,
            max_tokens: cfg.max_tokens,
            timeout_secs: cfg.timeout_secs,
            headers,
            request_identity,
            retry_config: RetryConfig {
                max_attempts,
                initial_delay: Duration::from_secs(1),
                max_delay: Duration::from_secs(60),
                backoff_multiplier: 2.0,
                jitter_factor: 0.1,
            },
            pool: Mutex::new(Vec::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn pooled_clients(&self) -> usize {
        self.pool
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    fn build_options(&self) -> open_agent::Result<AgentOptions> {
        let mut builder = AgentOptions::builder()
            .model(&self.model)
            .base_url(&self.base_url)
            .api_key(&self.api_key)
            .protocol(self.protocol)
            .timeout(self.timeout_secs);

        // Only send a temperature when one was configured. An unset value means the
        // field is omitted entirely, which is the only thing that works against a
        // model that rejects the parameter.
        if let Some(temperature) = self.temperature {
            builder = builder.temperature(temperature);
        }

        // Only set a ceiling when the user asked for one. open-agent-sdk 0.7.0
        // omits `max_tokens` from the request when the setter is never called,
        // so "unset" genuinely means "let the server decide" rather than the
        // implicit 4096 earlier versions substituted.
        if let Some(limit) = self.max_tokens {
            builder = builder.max_tokens(limit);
        }

        // No ordering rule here, and that is the point: `self.headers` is
        // already the effective set, resolved once when the client was built, so
        // this loop cannot get the precedence between drep's own `User-Agent`
        // and an operator's replacement for it wrong.
        for (name, value) in &self.headers {
            builder = builder.header(name, value);
        }

        builder.build()
    }

    fn acquire_client(&self) -> open_agent::Result<open_agent::Client> {
        if let Some(client) = self
            .pool
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop()
        {
            return Ok(client);
        }
        open_agent::Client::new(self.build_options()?)
    }

    fn release_client(&self, mut client: open_agent::Client) {
        client.clear_history();
        self.pool
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(client);
    }

    /// Send one prompt and return the extracted JSON.
    ///
    /// Concatenates `ContentBlock::Text` blocks in arrival order; other block
    /// variants are ignored. An empty response body is **retried** as a
    /// transport failure and, if it keeps coming back empty, surfaces as
    /// [`LlmError::Transport`] - see `run_one_query` for why "the model
    /// returned nothing" is not the deterministic outcome it looks like.
    ///
    /// A non-empty body that yields **no JSON at all** is retried up to
    /// [`NO_JSON_ATTEMPTS`] times and then becomes [`LlmError::Unparseable`],
    /// carrying an excerpt of what actually came back. A body that parsed only
    /// after brace-balancing ([`Extracted::Truncated`]) is returned
    /// immediately and never retried - that is the genuinely deterministic
    /// case, and the one the "never retry" rule was written for.
    pub async fn complete_json(
        &self,
        system_prompt: &str,
        user_content: &str,
    ) -> Result<Extracted, LlmError> {
        // The no-JSON retry is drep's own loop, deliberately *outside* the
        // SDK's. Handing "no JSON" to the SDK by returning `Err` would work,
        // but it would surface as `LlmError::Transport` once the attempts ran
        // out - and `Transport` fails over to the next provider and demotes
        // this one for the whole run. A model that answered in prose has told
        // us nothing about the endpoint: after these response retries the
        // chain may ask a fallback for this file, but must not demote this
        // provider.
        //
        // The SDK's own retry still runs inside each pass, so a transport
        // failure is handled by the layer that classifies it.
        let mut last_body = String::new();
        for _ in 0..NO_JSON_ATTEMPTS {
            let result: open_agent::Result<Answer> =
                retry_with_backoff_conditional(self.retry_config.clone(), || {
                    self.run_one_query(system_prompt, user_content)
                })
                .await;

            match result {
                Ok(Answer::Parsed(extracted)) => return Ok(extracted),
                // The server said why it stopped, and the reason rules out a
                // retry: the request hit a limit, so the same request hits the
                // same limit. This is the genuinely deterministic case the
                // original "never retry a non-empty body" rule was reaching
                // for - it just used "no JSON in the body" as the proxy, which
                // is not the same question.
                Ok(Answer::NoJson { text, finish }) if !worth_asking_again(&finish) => {
                    return Err(LlmError::ModelStopped {
                        finish: finish.as_str().to_owned(),
                        message: stopped_message(&finish, &text),
                    });
                }
                Ok(Answer::NoJson { text, .. }) => last_body = text,
                Err(e) => {
                    // The SDK exposes the status code separately (via
                    // `status_code`); reading it before formatting means the
                    // number survives as a number, and a later caller can
                    // branch on it rather than parsing the message.
                    //
                    // The message goes through `excerpt` like every other
                    // piece of endpoint text. For a non-success status it is
                    // the response body verbatim: a hostile or compromised
                    // endpoint chooses every byte, and the failure block
                    // prints it to the terminal, once for every file the
                    // demoted provider then skips.
                    let status = e.status_code();
                    let message = excerpt(&e.to_string(), TRANSPORT_EXCERPT_MAX);
                    return Err(LlmError::Transport { status, message });
                }
            }
        }

        Err(LlmError::Unparseable(format!(
            "no JSON in the response after {NO_JSON_ATTEMPTS} attempts; \
             the model answered: {}",
            excerpt(&last_body, RESPONSE_EXCERPT_MAX)
        )))
    }

    /// One attempt: stream the response, concatenate text, parse.
    ///
    /// Returns [`Answer::NoJson`] carrying the raw text when the query
    /// produced something we could not parse at all - the SDK's retry layer
    /// sees `Ok` and stops, leaving the decision to `complete_json`. Returns
    /// `Err(SdkError)` for a transport-level failure, including an unexplained
    /// empty response. An empty response with a terminal `Length` or
    /// `ContentFilter` reason stays [`Answer::NoJson`], because the reason says
    /// the same request cannot benefit from a retry.
    async fn run_one_query(
        &self,
        system_prompt: &str,
        user_content: &str,
    ) -> open_agent::Result<Answer> {
        let mut client = self.acquire_client()?;
        if !system_prompt.is_empty() {
            client
                .history_mut()
                .push(Message::system(system_prompt.to_owned()));
        }
        client.send(user_content).await?;
        let mut text = String::new();
        while let Some(block) = client.receive().await? {
            if let ContentBlock::Text(t) = block {
                text.push_str(&t.text);
            }
        }
        // `Unspecified` is the right default rather than a panic-if-absent:
        // several OpenAI-compatible servers never report a reason at all, and
        // "no information" is a distinct answer from "stopped normally".
        let finish = client
            .finish_reason()
            .cloned()
            .unwrap_or(FinishReason::Unspecified);
        self.release_client(client);

        // An empty body is a **transport** failure, not a parse failure.
        //
        // An empty response is provider flakiness, not a deterministic parse
        // failure for the prompt. Repeating the same request can immediately
        // succeed with findings.
        //
        // `Error::stream` is classified retryable by the SDK, which is both
        // accurate (the stream completed carrying no content) and nearly free:
        // a response with no output tokens cost nothing to produce, so asking
        // again is cheap. A *non-empty* body we cannot parse still returns
        // `Ok(None)` and still does not retry - that is the deterministic case
        // the split was built for, and re-sending it burns a full reasoning
        // call for the same answer.
        if text.trim().is_empty() && worth_asking_again(&finish) {
            return Err(open_agent::Error::stream(
                "the model returned an empty response",
            ));
        }

        Ok(match extract_json(&text) {
            Some(extracted) => Answer::Parsed(extracted),
            // The text is carried out rather than dropped. It was discarded
            // behind the constant "response contained no parseable JSON",
            // which made every occurrence of this failure look identical and
            // left no way to tell a refusal from a prose preamble from
            // reasoning that leaked into the content channel.
            None => Answer::NoJson { text, finish },
        })
    }
}

/// Build the fixed digest nested inside the response-cache key.
///
/// Length-prefixing through the cache's own encoder handles arbitrary UTF-8
/// header values without reserving an escaping byte. Only the digest is kept;
/// the framed credential-bearing text is never stored or logged.
fn build_request_identity(
    protocol: ApiProtocol,
    max_tokens: Option<u32>,
    headers: &BTreeMap<String, String>,
) -> Result<String, LlmError> {
    use crate::llm::cache::write_field;

    let mut identity = blake3::Hasher::new();
    write_field(&mut identity, protocol.as_str().as_bytes());
    match max_tokens {
        Some(limit) => {
            write_field(&mut identity, b"set");
            write_field(&mut identity, &limit.to_be_bytes());
        }
        None => write_field(&mut identity, b"unset"),
    }

    let mut canonical_headers = headers
        .iter()
        .map(|(name, value)| {
            let canonical =
                reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                    LlmError::NotConfigured(format!("header name `{name}` cannot be encoded"))
                })?;
            Ok((canonical, value))
        })
        .collect::<Result<Vec<_>, LlmError>>()?;
    canonical_headers.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    let header_count = u64::try_from(canonical_headers.len())
        .expect("the process cannot hold more than u64::MAX headers");
    write_field(&mut identity, &header_count.to_be_bytes());
    for (name, value) in canonical_headers {
        write_field(&mut identity, name.as_str().as_bytes());
        write_field(&mut identity, value.as_bytes());
    }
    Ok(identity.finalize().to_hex().to_string())
}

/// What one query produced, before the retry decision.
///
/// `NoJson` carries the body so the failure can be diagnosed and so
/// `complete_json` can decide whether to ask again. The SDK's retry layer
/// treats both variants as success and stops, which is what keeps the
/// no-JSON decision here rather than inside it.
enum Answer {
    Parsed(Extracted),
    /// No JSON at all, with why generation stopped. The reason decides whether
    /// asking again can possibly help.
    NoJson {
        text: String,
        finish: FinishReason,
    },
}

/// How many times a response carrying no JSON at all is asked for again.
///
/// Not the same question as the SDK's transport retry, and deliberately a
/// small number: each attempt is a full reasoning call. The rule this replaced
/// never retried, justified as "the same prompt truncates the same way" - but
/// that is [`Extracted::Truncated`], a different branch. A response with *no
/// JSON at all* did not truncate an answer, it never produced one, and in
/// practice it does not repeat: drep's own gated push failed on a different
/// file each run, and each failing file analyzed cleanly when asked again.
///
/// Three total attempts, so two local retries before the provider chain may
/// ask a fallback. Production output has been visibly garbled twice in a row
/// and then parsed unchanged on a later run; the third attempt salvages that
/// case without demoting an otherwise healthy provider.
pub const NO_JSON_ATTEMPTS: u32 = 3;

/// Whether asking the same question again could produce a different answer.
///
/// `false` for the reasons that are a property of the *request*: a token cap is
/// hit identically every time, and a content filter that refused this payload
/// refuses it again. `true` where the server told us nothing useful, because a
/// model at temperature above zero can simply answer differently - which is
/// what drep's own gated push demonstrated, failing on a different file each
/// run with every failing file analyzing cleanly when asked again.
fn worth_asking_again(finish: &FinishReason) -> bool {
    // Written as a negated match on the two request-shaped reasons rather than
    // as an enumeration of the rest. `FinishReason` is `#[non_exhaustive]`, so
    // a wildcard arm is required either way - and an enumerated "everything
    // else is retryable" arm sitting above it is behaviourally identical to the
    // wildcard, which makes it undeletable-but-unobservable: exactly the dead
    // code the mutation gate exists to find.
    //
    // The consequence of the wildcard is deliberate: a reason a later SDK adds
    // defaults to retrying. The retry is bounded and cheap to be wrong about,
    // whereas refusing to retry something transient fails a commit outright.
    !matches!(
        finish,
        // A token cap is hit identically every time - drep sends no
        // `max_tokens`, so the cap is the server's. A content filter that
        // refused this payload refuses it again.
        FinishReason::Length | FinishReason::ContentFilter
    )
}

/// A sentence a user can act on, for the reasons that end the attempt.
///
/// The two cases want different actions - one is "this file is too big for this
/// model in one pass", the other is "this provider refused the content" - so
/// they do not share a message.
fn stopped_message(finish: &FinishReason, text: &str) -> String {
    match finish {
        FinishReason::Length => format!(
            "the model hit its output token limit before producing any JSON. \
             This file is too large for this model to review in one request - \
             split it, or use a provider with a larger output budget. \
             It managed: {}",
            excerpt(text, RESPONSE_EXCERPT_MAX)
        ),
        _ => format!(
            "the model stopped ({}) before producing any JSON: {}",
            finish.as_str(),
            excerpt(text, RESPONSE_EXCERPT_MAX)
        ),
    }
}

#[cfg(test)]
mod tests;

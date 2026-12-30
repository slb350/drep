//! The provider chain: an ordered list of LLM providers, tried in turn.
//!
//! Failover handles one common local-gate failure: an unavailable local
//! endpoint otherwise blocks **every** commit because "could not analyze" is a
//! hard stop by design.
//!
//! ## Two independent questions about a failure
//!
//! - `should_failover` — does the next provider get asked? HTTP transport
//!   failures advance the chain for 408, 429, 5xx and status-less failures
//!   (timeout, connection refused, an empty body). A backend may also report a
//!   typed usage-limit failure. A 401/403 or backend authentication failure
//!   must **not** advance: that is misconfiguration, and quietly asking a
//!   second provider masks it. An unparseable non-empty response advances only
//!   after its own three response attempts.
//! - `is_sticky` — is the failure remembered for the rest of the run? Every
//!   endpoint-level failure that advances the chain, plus the two that are a property of the
//!   connection rather than the request: a stale API key returns 401 for every
//!   file, and re-handshaking forty-nine times to be told so again is pure
//!   wall-clock on a commit gate that is going to exit 2 anyway. A *request*
//!   -level 4xx is deliberately excluded - remembering one would let a single
//!   oversized payload stop the chain for every later file.
//!   Unparseable output is excluded for the same reason: it belongs to one
//!   model response, even though a fallback may salvage that file.
//!
//! Conflating the two is what makes a chain either mask a bad key or re-ask a
//! dead endpoint once per file. A remembered failure is then replayed through
//! `should_failover` exactly as a live one would be, so a demoted 401 still
//! stops the chain and a demoted 500 still advances it.
//!
//! An **empty** response does fail over. It reaches here as
//! `Transport { status: None }` only after the SDK has already retried it, and
//! a provider that keeps answering with nothing is as unusable as one that is
//! down - which is exactly the flakiness that failed 7 of 49 files on drep's
//! own first gated push. It also produced zero output tokens, so the attempts
//! it burned cost almost nothing.
//!
//! ## The cache key moves with the provider
//!
//! The key is computed from the provider's *backend identity and* model, so it is
//! computed **inside** the loop, once per provider tried. Keying provider 1 and
//! then letting provider 2 serve the answer would file that answer under a key
//! it did not come from, and a later run with provider 1 healthy would get a
//! hit that never came from provider 1. [`Served::key`] is the key of the
//! provider that actually answered; the caller stores under that key or not at
//! all.
//!
//! The backend is in the key because a model name is not an identity: one model
//! served locally, through an API and through a ChatGPT subscription can have
//! the same name while producing three distinct request paths.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::config::LlmConfig;
use crate::llm::backend::{BackendFactory, ProviderBackend};
use crate::llm::cache::{Cache, CacheKey};
use crate::llm::concurrency::{Limiter, LimiterGuard};
use crate::llm::error::LlmError;
use crate::llm::json_parsing::Extracted;

mod policy;
use policy::{is_sticky, should_failover};

/// Providers that have answered at least one excerpt of a split file.
pub(crate) type FileProviders = Mutex<BTreeSet<usize>>;

/// One provider, its concurrency budget and run-scoped state.
///
/// The limiter is per provider rather than per process because the slot
/// represents in-flight backend work, and `max_concurrent`
/// is configured per `[[llm]]` entry. A single shared limiter would apply the
/// local model's generous budget to a rate-limited cloud endpoint.
///
/// `down` and `served` live here rather than in vectors parallel to the
/// provider list. Parallel vectors force a length invariant the type system
/// cannot check, and make every reader defensive about an index that is
/// structurally always valid — a `mark_down` that silently did nothing on an
/// out-of-range index would be invisible.
///
/// The cache identity is computed once because it includes stable backend
/// metadata such as the Codex CLI version. The model and display location stay
/// on the backend so reporting cannot drift from the client that is used.
#[derive(Debug)]
pub struct Provider {
    /// `pub(crate)` for the same reason `LlmClient`'s fields are: the test
    /// fixtures build a chain through the production `ProviderChain::new` and
    /// then shrink only the backoff delays, so a retry test does not spend
    /// seconds asleep. Not part of the public API.
    pub(crate) backend: ProviderBackend,
    identity: String,
    limiter: Limiter,
    /// Why this provider was demoted, set once. `OnceLock` rather than a
    /// `Mutex<Option<_>>` because the value is write-once and read-often, and
    /// first-writer-wins is the semantics we want anyway — concurrent files
    /// hitting the same dead endpoint should record the first reason, not race
    /// to overwrite it.
    down: OnceLock<LlmError>,
    /// How many files this provider reviewed, cache hits included.
    served: AtomicUsize,
    /// Includes each answer for a split file.
    served_requests: AtomicUsize,
}

impl Provider {
    /// The model this provider asks for.
    pub fn model(&self) -> &str {
        self.backend.model()
    }

    /// The backend-neutral location this provider talks to.
    pub fn location(&self) -> std::borrow::Cow<'_, str> {
        self.backend.location()
    }

    /// The concurrency budget for this provider's backend.
    ///
    /// Exposed because it is the only thing that can demonstrate the limiter
    /// works: wiremock never overlaps requests, so neither an in-flight
    /// counter nor wall-clock can tell a working limiter from a deleted one.
    /// Observing `available()` while the analysis runs can.
    pub fn limiter(&self) -> &Limiter {
        &self.limiter
    }

    /// Files answered by this provider, counting cached answers and grouping
    /// parts of the same review even across cache preflight and live work.
    pub fn served(&self) -> usize {
        self.served.load(Ordering::Relaxed)
    }

    /// Fresh activity must remain observable even for a partially cached file.
    pub(crate) fn served_requests(&self) -> usize {
        self.served_requests.load(Ordering::Relaxed)
    }

    /// Whether this provider has been demoted for the rest of the run.
    pub fn is_down(&self) -> bool {
        self.down.get().is_some()
    }

    /// Why it was demoted, if it was.
    fn down_reason(&self) -> Option<&LlmError> {
        self.down.get()
    }

    /// Demote for the rest of the run, recording why. First writer wins; a
    /// concurrent second failure is dropped rather than overwriting the reason
    /// a user is about to read.
    fn mark_down(&self, err: LlmError) {
        let _ = self.down.set(err);
    }

    fn record_served(&self, index: usize, providers: Option<&FileProviders>) {
        self.served_requests.fetch_add(1, Ordering::Relaxed);
        // Publish the first credit before another excerpt can see it in the set.
        let mut seen = providers.map(|file| file.lock().unwrap());
        if seen.as_mut().is_none_or(|set| set.insert(index)) {
            self.served.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// This provider's cache key for one prompt.
    ///
    /// The single definition of "which key belongs to which provider". It lives
    /// here rather than at the call site so a test cannot compute the key a
    /// different way than production does - which is exactly how the endpoint
    /// went missing from it: the tests spelled out `model` and `temperature` by
    /// hand and agreed with the bug.
    pub fn cache_key(&self, cache: &Cache, system_prompt: &str, user_content: &str) -> CacheKey {
        let _ = cache;
        let payload = Cache::payload_hasher(system_prompt, user_content);
        self.cache_key_from_payload(&payload)
    }

    fn cache_key_from_payload(&self, payload: &blake3::Hasher) -> CacheKey {
        Cache::key_from_payload(
            payload,
            &self.identity,
            self.model(),
            self.backend.request_identity(),
            self.backend.temperature(),
        )
    }

    #[cfg(test)]
    pub(crate) fn for_test(backend: ProviderBackend, max_concurrent: usize) -> Self {
        let identity = backend.identity();
        Self {
            backend,
            identity,
            limiter: Limiter::new(max_concurrent),
            down: OnceLock::new(),
            served: AtomicUsize::new(0),
            served_requests: AtomicUsize::new(0),
        }
    }
}

/// One provider's contribution to a failed file.
///
/// `skipped` distinguishes "tried now and failed" from "already down from
/// earlier in this run". Both are worth reporting: a user reading why a file
/// went unanalyzed needs to know the local endpoint has been dead since file
/// three, not just that the cloud fallback then returned a 401.
#[derive(Debug)]
pub struct Attempt {
    /// Zero-based position in the chain. Rendered one-based.
    pub provider: usize,
    /// The model that provider asks for, for a message the user can act on.
    pub model: String,
    /// Why it failed.
    pub error: LlmError,
    /// True when this provider was already marked down and was not contacted
    /// for this file.
    pub skipped: bool,
}

impl Attempt {
    fn new(index: usize, provider: &Provider, error: LlmError, skipped: bool) -> Self {
        Self {
            provider: index,
            model: provider.model().to_owned(),
            error,
            skipped,
        }
    }
}

/// No provider produced an answer, with what each one contributed.
///
/// `attempts` is never empty: [`ProviderChain::new`] rejects an empty chain, so
/// a file that could not be analyzed always names at least one provider. It can
/// be *shorter* than `chain_len` — a 401 at the head stops the chain, and the
/// providers below it were never consulted.
///
/// `chain_len` is carried so the caller can tell "the only provider failed"
/// from "a chain stopped early", which are the same `attempts.len() == 1` but
/// very different questions for the user.
#[derive(Debug)]
pub struct ChainError {
    pub attempts: Vec<Attempt>,
    pub chain_len: usize,
}

/// A response, and which provider produced it.
///
/// `key` is that provider's cache key - the caller stores under it, so the
/// entry is filed against the model that actually answered.
#[derive(Debug)]
pub struct Served {
    /// Zero-based position in the chain.
    pub provider: usize,
    /// The cache key of the provider that answered.
    pub key: CacheKey,
    /// What came back.
    pub extracted: Extracted,
    /// True when the cache answered and no request was made.
    pub from_cache: bool,
}

/// A fresh batch takes the first available provider's permit before
/// allocating another file future. A fallback acquires its own permit.
pub(crate) enum Review<'a> {
    PreferCache,
    Fresh,
    Admitted(Admission<'a>),
}

/// Constructed only by the chain so the permit always belongs to its provider.
pub(crate) struct Admission<'a> {
    provider: &'a Provider,
    guard: LimiterGuard<'a>,
}

/// An ordered chain of providers with sticky demotion.
///
/// Built once per process from `Config::providers()` and shared across the
/// analyzer, so the demotion one file discovers is visible to every other.
#[derive(Debug)]
pub struct ProviderChain {
    /// `pub(crate)` so the test fixtures can shrink the per-provider backoff.
    /// See [`Provider`].
    pub(crate) providers: Vec<Provider>,
}

impl ProviderChain {
    #[cfg(test)]
    pub(crate) fn for_test(providers: impl IntoIterator<Item = (ProviderBackend, usize)>) -> Self {
        Self {
            providers: providers
                .into_iter()
                .map(|(backend, max_concurrent)| Provider::for_test(backend, max_concurrent))
                .collect(),
        }
    }

    /// Build a chain from the enabled providers, in order.
    ///
    /// A misconfigured entry is fatal rather than skipped. Skipping it would
    /// be the same masking that the 401 rule forbids: an endpoint-less
    /// `[[llm]]` block is a broken install, and a gate that quietly routes
    /// around it is a gate reporting on a configuration the user did not
    /// write. The index is carried into the message because with several
    /// providers "LLM model is not set" does not say which one.
    pub fn new(cfgs: &[&LlmConfig]) -> Result<Self, LlmError> {
        if cfgs.is_empty() {
            return Err(LlmError::NotConfigured(
                "no enabled `[[llm]]` provider".to_string(),
            ));
        }
        Self::validate_capacities(cfgs)?;
        let mut providers = Vec::with_capacity(cfgs.len());
        let mut factory = BackendFactory::new();
        for (index, cfg) in cfgs.iter().enumerate() {
            let backend = factory
                .build(cfg)
                .map_err(|err| LlmError::NotConfigured(format!("[[llm]] #{}: {err}", index + 1)))?;
            let identity = backend.identity();
            providers.push(Provider {
                backend,
                identity,
                limiter: Limiter::new(cfg.max_concurrent),
                down: OnceLock::new(),
                served: AtomicUsize::new(0),
                served_requests: AtomicUsize::new(0),
            });
        }
        Ok(Self { providers })
    }

    /// Check effective limits after site policy, without constructing a
    /// backend. Direct library callers may bypass TOML validation entirely.
    pub(crate) fn validate_capacities(cfgs: &[&LlmConfig]) -> Result<(), LlmError> {
        for (index, cfg) in cfgs.iter().enumerate() {
            if !(1..=Limiter::MAX_CAPACITY).contains(&cfg.max_concurrent) {
                return Err(LlmError::NotConfigured(format!(
                    "[[llm]] #{}: max_concurrent must be between 1 and {}",
                    index + 1,
                    Limiter::MAX_CAPACITY
                )));
            }
        }
        Ok(())
    }

    /// The providers, in preference order.
    pub fn providers(&self) -> &[Provider] {
        &self.providers
    }

    /// Admit one fresh file at a time. Ignore demoted providers here, but
    /// still replay their errors in order in the normal failover loop.
    pub(crate) async fn admit_fresh(&self) -> Review<'_> {
        for provider in &self.providers {
            match provider.down_reason() {
                Some(err) if should_failover(err) => continue,
                Some(_) => break,
                None => {
                    return Review::Admitted(Admission {
                        provider,
                        guard: provider.limiter.acquire().await,
                    });
                }
            }
        }
        Review::Fresh
    }

    /// Send one prompt down the chain, consulting the cache per provider.
    ///
    /// Returns the first answer anyone gives, or every provider's reason for
    /// not giving one.
    pub async fn complete_json(
        &self,
        system_prompt: &str,
        user_content: &str,
        cache: &Cache,
    ) -> Result<Served, ChainError> {
        self.complete_with(
            system_prompt,
            user_content,
            || Ok(user_content),
            cache,
            Review::PreferCache,
            None,
        )
        .await
    }

    /// Send one prompt down the chain without accepting a cached answer.
    ///
    /// Used only after a cache-only preflight has identified an exact miss and
    /// the caller has reserved authority for a fresh provider pass.
    pub async fn complete_json_fresh(
        &self,
        system_prompt: &str,
        user_content: &str,
        cache: &Cache,
    ) -> Result<Served, ChainError> {
        self.complete_with(
            system_prompt,
            user_content,
            || Ok(user_content),
            cache,
            Review::Fresh,
            None,
        )
        .await
    }

    /// Keep the validated text across immediate attempts. A queued miss
    /// retains its key but releases its text until the permit is available.
    pub(crate) async fn complete_with<T: AsRef<str>, E: From<ChainError>>(
        &self,
        system: &str,
        text: T,
        render: impl Fn() -> Result<T, E>,
        cache: &Cache,
        review: Review<'_>,
        providers: Option<&FileProviders>,
    ) -> Result<Served, E> {
        let consult_cache = matches!(review, Review::PreferCache);
        let mut admission = match review {
            Review::Admitted(slot) => Some(slot),
            _ => None,
        };
        let mut attempts = Vec::new();
        let mut prepared = Some(text);
        for (index, provider) in self.providers.iter().enumerate() {
            let key = if consult_cache {
                let text = prompt_text(&mut prepared, &render)?;
                let key = provider.cache_key(cache, system, text);
                if let Some(hit) = cached_for(index, provider, &key, cache, providers) {
                    return Ok(hit);
                }
                Some(key)
            } else {
                None
            };

            let permit = admission
                .take_if(|slot| std::ptr::eq(slot.provider, provider))
                .map(|slot| slot.guard);
            let attempt = match provider.acquire(index, permit, &mut prepared).await {
                Err(skipped) => skipped,
                Ok(_guard) => {
                    let text = prompt_text(&mut prepared, &render)?;
                    // Keep SDK state out of futures parked on the limiter.
                    match Box::pin(provider.request(system, text)).await {
                        Ok(extracted) => {
                            provider.record_served(index, providers);
                            return Ok(Served {
                                provider: index,
                                key: key.unwrap_or_else(|| provider.cache_key(cache, system, text)),
                                extracted,
                                from_cache: false,
                            });
                        }
                        Err(error) => Attempt::new(index, provider, error, false),
                    }
                }
            };
            let advance = should_failover(&attempt.error);
            attempts.push(attempt);
            if !advance {
                break;
            }
        }
        Err(self.error(attempts).into())
    }

    /// Return the first cached answer in provider order without contacting any
    /// backend. A miss is not a provider failure: nothing was attempted and no
    /// provider should be demoted merely because this machine has not reviewed
    /// the payload yet.
    pub fn cached_json(
        &self,
        system_prompt: &str,
        user_content: &str,
        cache: &Cache,
    ) -> Option<Served> {
        self.cached_json_for(system_prompt, user_content, cache, None)
    }

    pub(crate) fn cached_json_for(
        &self,
        system_prompt: &str,
        user_content: &str,
        cache: &Cache,
        providers: Option<&FileProviders>,
    ) -> Option<Served> {
        let payload = Cache::payload_hasher(system_prompt, user_content);
        for (index, provider) in self.providers.iter().enumerate() {
            let key = provider.cache_key_from_payload(&payload);
            if let Some(served) = cached_for(index, provider, &key, cache, providers) {
                return Some(served);
            }
        }
        None
    }

    fn error(&self, attempts: Vec<Attempt>) -> ChainError {
        ChainError {
            attempts,
            chain_len: self.providers.len(),
        }
    }
}

/// The original validated text survives immediate failover. Only a wait
/// requires rendering again from the caller's immutable snapshot.
fn prompt_text<'a, T: AsRef<str>, E>(
    prepared: &'a mut Option<T>,
    render: &impl Fn() -> Result<T, E>,
) -> Result<&'a str, E> {
    let text = match prepared {
        Some(text) => text,
        None => prepared.insert(render()?),
    };
    Ok((*text).as_ref())
}

impl Provider {
    async fn request(&self, system: &str, text: &str) -> Result<Extracted, LlmError> {
        let result = self.backend.complete_json(system, text).await;
        if let Err(err) = &result
            && is_sticky(err)
        {
            self.mark_down(err.clone());
        }
        result
    }

    /// Release the rendered copy before parking. A failure on another
    /// file can demote this provider while we wait, so check again on wake.
    async fn acquire<'a, T>(
        &'a self,
        index: usize,
        permit: Option<LimiterGuard<'a>>,
        prepared: &mut Option<T>,
    ) -> Result<LimiterGuard<'a>, Attempt> {
        let check = || match self.down_reason() {
            Some(error) => Err(Attempt::new(index, self, error.clone(), true)),
            None => Ok(()),
        };
        check()?;
        let guard = match permit.or_else(|| self.limiter.try_acquire()) {
            Some(guard) => guard,
            None => {
                *prepared = None;
                self.limiter.acquire().await
            }
        };
        check()?;
        Ok(guard)
    }
}

/// Build the one canonical cache-hit result, including served accounting.
fn cached_for(
    index: usize,
    provider: &Provider,
    key: &CacheKey,
    cache: &Cache,
    providers: Option<&FileProviders>,
) -> Option<Served> {
    let value = cache.get(key)?;
    provider.record_served(index, providers);
    Some(Served {
        provider: index,
        key: key.clone(),
        extracted: Extracted::Complete(value),
        from_cache: true,
    })
}

#[cfg(test)]
mod tests;

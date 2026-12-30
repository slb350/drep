//! The cache key moves with the provider.
//!
//! A test that mounts a dead provider A and a healthy provider B proves the
//! loop advances; it proves nothing about whether the key advanced with it. If
//! it did not, provider B's answer is
//! filed under provider A's key, and the next run - with A back up - gets a
//! hit that never came from A. That bug ships green under every test in
//! `failover.rs`.

use std::collections::BTreeMap;

use serde_json::json;
use wiremock::ResponseTemplate;

use super::support::{CONTENT, GOOD_JSON, SYSTEM, server_returning_json};
use crate::config::LlmConfig;
use crate::llm::cache::{Cache, CacheKey};
use crate::llm::chain::{ChainError, FileProviders, ProviderChain, Review};
use crate::llm::json_parsing::Extracted;
use crate::test_support::{
    cfg_for, fast_retry_chain, mount_sse, request_count, server_failing_with, sse, temp_cache,
};

fn key_config() -> LlmConfig {
    LlmConfig {
        enabled: true,
        endpoint: Some("http://example.invalid/v1".into()),
        model: Some("same-model".into()),
        ..LlmConfig::default()
    }
}

fn provider_key(config: &LlmConfig) -> CacheKey {
    // Construction and key derivation perform no filesystem or network I/O.
    let cache = Cache::new("unused-key-cache".into(), 30, 1024);
    let chain = ProviderChain::new(&[config]).expect("valid provider config");
    chain.providers()[0].cache_key(&cache, SYSTEM, CONTENT)
}

#[tokio::test]
async fn a_split_file_is_counted_once_before_the_analyzer_handles_each_answer() {
    let server = server_returning_json().await;
    let chain = fast_retry_chain(&[
        cfg_for(&server, "primary", 1),
        cfg_for(&server, "fallback", 1),
    ]);
    let (cache, _dir) = temp_cache();
    let file = FileProviders::default();
    for (index, content) in [(0, "excerpt 1"), (0, "excerpt 2"), (1, "excerpt 3")] {
        let provider = &chain.providers()[index];
        let key = provider.cache_key(&cache, SYSTEM, content);
        cache.put(&key, &json!({"issues":[]})).unwrap();
        chain
            .cached_json_for(SYSTEM, content, &cache, Some(&file))
            .unwrap();
        // A concurrent observer can sample this before the analyzer finishes.
        assert_eq!(provider.served(), 1);
    }
    let provider = &chain.providers()[0];
    for content in ["excerpt 1", "excerpt 4"] {
        chain
            .complete_with(
                SYSTEM,
                content,
                || Ok::<_, ChainError>(content),
                &cache,
                Review::PreferCache,
                Some(&file),
            )
            .await
            .unwrap();
        assert_eq!(provider.served(), 1);
    }
    assert_eq!(provider.served_requests(), 4);
    assert_eq!(request_count(&server).await, 1);
    chain.cached_json(SYSTEM, "excerpt 1", &cache).unwrap();
    assert_eq!(provider.served(), 2, "standalone calls are independent");
    chain
        .complete_json_fresh(SYSTEM, CONTENT, &cache)
        .await
        .unwrap();
    assert_eq!(provider.served(), 3);
    assert_eq!(provider.served_requests(), 6);
}

/// The key handed back names the model that answered, not the model that was
/// asked first.
#[tokio::test]
async fn the_returned_key_belongs_to_the_provider_that_answered() {
    let dead = server_failing_with(500).await;
    let healthy = server_returning_json().await;
    let (cache, _dir) = temp_cache();
    let head = cfg_for(&dead, "model-a", 1);
    let tail = cfg_for(&healthy, "model-b", 1);
    let chain = fast_retry_chain(&[head, tail]);

    let served = chain
        .complete_json(SYSTEM, CONTENT, &cache)
        .await
        .expect("provider 2 answers");

    let key_a = chain.providers()[0].cache_key(&cache, SYSTEM, CONTENT);
    let key_b = chain.providers()[1].cache_key(&cache, SYSTEM, CONTENT);
    assert_ne!(key_a, key_b, "the two models must key differently");
    assert_eq!(
        served.key, key_b,
        "the answer must be filed under the key of the provider that gave it"
    );
    assert_ne!(
        served.key, key_a,
        "filing provider 2's answer under provider 1's key is the bug this test exists for"
    );
}

/// The full round trip: B's answer is stored, then A comes back up and is
/// asked again rather than served B's cached answer.
///
/// The assertion that matters is `request_count(&head) == 1`. A chain that
/// keyed on the head would find a hit here and never contact A at all - and
/// the user would be told their local model reviewed the file when a paid
/// endpoint had.
#[tokio::test]
async fn a_later_run_with_the_head_restored_does_not_get_the_fallback_s_cached_answer() {
    let (cache, _dir) = temp_cache();
    let head = server_failing_with(500).await;
    let tail = server_returning_json().await;
    let configs = [cfg_for(&head, "model-a", 1), cfg_for(&tail, "model-b", 1)];

    // Run one: the head is down, the tail answers, the caller stores it.
    {
        let chain = fast_retry_chain(&configs);
        let served = chain
            .complete_json(SYSTEM, CONTENT, &cache)
            .await
            .expect("provider 2 answers");
        assert_eq!(served.provider, 1);
        cache
            .put(&served.key, &json!({"issues": [], "summary": "clean"}))
            .expect("cache write");
    }

    // Keep both endpoint identities. A new server URI would miss even if run
    // one had incorrectly stored the fallback response under the head's key.
    head.reset().await;
    mount_sse(
        &head,
        ResponseTemplate::new(200).set_body_raw(sse(&[GOOD_JSON]), "text/event-stream"),
    )
    .await;
    let chain = fast_retry_chain(&configs);
    let served = chain
        .complete_json(SYSTEM, CONTENT, &cache)
        .await
        .expect("the restored head answers");

    assert_eq!(served.provider, 0, "the restored head serves the file");
    assert!(
        !served.from_cache,
        "the head has no cached answer of its own - the stored entry was the fallback's"
    );
    assert_eq!(
        request_count(&head).await,
        1,
        "the restored head must actually be contacted"
    );
}

/// A cached answer for the head short-circuits the whole chain, and costs no
/// request anywhere.
#[tokio::test]
async fn a_cache_hit_on_the_head_asks_nobody() {
    let head = server_returning_json().await;
    let tail = server_returning_json().await;
    let (cache, _dir) = temp_cache();
    let chain = fast_retry_chain(&[cfg_for(&head, "model-a", 1), cfg_for(&tail, "model-b", 1)]);

    let planted = serde_json::from_str::<serde_json::Value>(GOOD_JSON).expect("fixture parses");
    cache
        .put(
            &chain.providers()[0].cache_key(&cache, SYSTEM, CONTENT),
            &planted,
        )
        .expect("cache write");

    let served = chain
        .complete_json(SYSTEM, CONTENT, &cache)
        .await
        .expect("the cache answers");

    assert_eq!(served.provider, 0);
    assert!(served.from_cache);
    assert!(matches!(served.extracted, Extracted::Complete(_)));
    assert_eq!(request_count(&head).await, 0);
    assert_eq!(request_count(&tail).await, 0);
}

/// A cached answer for the *fallback* is used when the head is down, without
/// contacting the fallback.
///
/// The discriminating half of the previous test: a chain that computed the key
/// once, before the loop, would look up the head's key against the fallback and
/// miss - paying for a request it did not need.
#[tokio::test]
async fn a_cache_hit_on_the_fallback_is_found_after_the_head_fails() {
    let dead = server_failing_with(500).await;
    let tail = server_returning_json().await;
    let (cache, _dir) = temp_cache();
    let chain = fast_retry_chain(&[cfg_for(&dead, "model-a", 1), cfg_for(&tail, "model-b", 1)]);

    let planted = serde_json::from_str::<serde_json::Value>(GOOD_JSON).expect("fixture parses");
    cache
        .put(
            &chain.providers()[1].cache_key(&cache, SYSTEM, CONTENT),
            &planted,
        )
        .expect("cache write");

    let served = chain
        .complete_json(SYSTEM, CONTENT, &cache)
        .await
        .expect("the fallback's cache answers");

    assert_eq!(served.provider, 1);
    assert!(served.from_cache);
    assert_eq!(
        request_count(&tail).await,
        0,
        "the fallback's cached answer must be found before a request is made"
    );
}

/// Two providers running the *same model* at different endpoints do not share
/// a cache entry.
///
/// The sibling tests above all use distinct model names, which is what let this
/// through: the key was built from the model and the temperature alone, so a
/// local llama.cpp and a cloud endpoint both serving `qwen3-30b-a3b` - the
/// canonical failover pair, one open model in two places - produced the *same*
/// key. The fallback's answer was then filed where the head would look for its
/// own, and a later run with the head restored got a hit it never produced.
/// Same defect as keying on the head; invisible to a test that varies the
/// model.
#[tokio::test]
async fn two_endpoints_serving_the_same_model_do_not_share_a_cache_entry() {
    let (cache, _dir) = temp_cache();
    const MODEL: &str = "qwen3-30b-a3b";

    // Run one's servers are bound here, not inside the block, and stay alive
    // for the whole test. Dropping them frees their ephemeral ports, and Linux
    // hands the next listener a port it just released - so `revived` below came
    // up on the address `healthy` had used, the two endpoints were the same
    // string, and the keys matched. That failed only on Linux, and only in CI:
    // macOS does not recycle a port that eagerly.
    let dead = server_failing_with(500).await;
    let healthy = server_returning_json().await;

    // Run one: the head is down, the fallback answers, the caller stores it.
    let fallback_key = {
        let chain = fast_retry_chain(&[cfg_for(&dead, MODEL, 1), cfg_for(&healthy, MODEL, 1)]);
        let served = chain
            .complete_json(SYSTEM, CONTENT, &cache)
            .await
            .expect("the fallback answers");
        assert_eq!(served.provider, 1);
        cache
            .put(&served.key, &json!({"issues": [], "summary": "clean"}))
            .expect("cache write");
        served.key
    };

    // Run two: the head is back. It shares the model name, so a key built from
    // the model alone would hit the fallback's entry.
    let revived = server_returning_json().await;
    let spare = server_returning_json().await;
    assert_ne!(
        revived.uri(),
        healthy.uri(),
        "the test needs two genuinely different endpoints to compare keys"
    );
    let chain = fast_retry_chain(&[cfg_for(&revived, MODEL, 1), cfg_for(&spare, MODEL, 1)]);
    let served = chain
        .complete_json(SYSTEM, CONTENT, &cache)
        .await
        .expect("the restored head answers");

    assert_eq!(served.provider, 0, "the restored head serves the file");
    assert_ne!(
        served.key, fallback_key,
        "two endpoints must key differently even when they name the same model"
    );
    assert!(
        !served.from_cache,
        "the head has no entry of its own - the stored one was the fallback's"
    );
    assert_eq!(
        request_count(&revived).await,
        1,
        "the restored head must actually be contacted"
    );
}

/// Two providers differing only in `temperature` do not share a cache entry.
///
/// `Provider::cache_key` reads the temperature through `LlmClient::temperature`,
/// while the request itself reads the field directly - so an accessor returning
/// a constant would send the configured temperature and file the answer under a
/// key naming a different one. That is the same shape as the missing endpoint:
/// the request goes one place and the key names another, and every
/// varies-the-model test passes throughout.
#[test]
fn two_providers_differing_only_in_temperature_key_differently() {
    let mut cool = key_config();
    cool.temperature = Some(0.0);
    let mut warm = key_config();
    warm.temperature = Some(1.0);

    assert_ne!(
        provider_key(&cool),
        provider_key(&warm),
        "temperature changes the answer, so it must change the key"
    );
}

/// A configured output ceiling changes the request and therefore the answer
/// eligible for reuse. A complete response under a small ceiling can still be
/// valid JSON, so completeness alone cannot keep it out of the cache.
#[test]
fn two_providers_differing_only_in_max_tokens_key_differently() {
    let mut unset = key_config();
    unset.max_tokens = None;
    let mut short = key_config();
    short.max_tokens = Some(1_024);
    let mut long = key_config();
    long.max_tokens = Some(32_768);

    let keys = [&unset, &short, &long].map(provider_key);

    assert!(
        keys[0] != keys[1] && keys[0] != keys[2] && keys[1] != keys[2],
        "unset, low and high ceilings are three requests: {keys:?}"
    );
}

/// Arbitrary caller headers can select a route, tenant or feature variant.
/// The cache cannot know which names are answer-affecting, so their effective
/// values are part of request identity by default.
#[test]
fn two_providers_differing_only_in_a_header_value_key_differently() {
    let mut blue = key_config();
    blue.headers = BTreeMap::from([("X-Model-Route".to_owned(), "blue".to_owned())]);
    let mut green = key_config();
    green.headers = BTreeMap::from([("X-Model-Route".to_owned(), "green".to_owned())]);

    assert_ne!(
        provider_key(&blue),
        provider_key(&green),
        "a different route must not reuse the previous route's answer"
    );
}

/// HTTP header names are case-insensitive on the wire, so spelling alone must
/// not discard a warm cache when the effective request is otherwise identical.
#[test]
fn equivalent_header_name_casing_has_one_cache_identity() {
    let mut title_case = key_config();
    title_case.headers = BTreeMap::from([("X-Model-Route".to_owned(), "blue".to_owned())]);
    let mut lower_case = key_config();
    lower_case.headers = BTreeMap::from([("x-model-route".to_owned(), "blue".to_owned())]);

    assert_eq!(
        provider_key(&title_case),
        provider_key(&lower_case),
        "header spelling does not change the HTTP request"
    );
}

/// Same endpoint, same model, two protocols. `api.minimax.io` genuinely serves
/// `MiniMax-M3` over both `/v1` and `/anthropic/v1`, so this is the shape the
/// key has to separate - and neither the endpoint nor the model does it.
#[test]
fn two_providers_differing_only_in_protocol_key_differently() {
    let openai = key_config();
    let mut anthropic = key_config();
    anthropic.protocol = Some("anthropic".into());

    assert_ne!(
        provider_key(&openai),
        provider_key(&anthropic),
        "two protocols are two requests, so they must be two keys"
    );
}

/// An unset temperature is a different request from any set one, and
/// `Provider::cache_key` is the single definition that has to say so.
#[test]
fn an_unset_temperature_keys_differently_through_the_provider() {
    let mut unset = key_config();
    unset.temperature = None;
    let mut set = key_config();
    set.temperature = Some(0.2);

    assert_ne!(
        provider_key(&unset),
        provider_key(&set),
        "omitting the parameter lets the server pick, so the answers differ"
    );
}

/// Poll the queued review itself. No timers or server concurrency are involved.
/// Both modes release the initial rendered copy before parking.
#[tokio::test]
async fn queued_reviews_hold_no_rendered_prompt_and_do_not_recheck_cache() {
    use std::cell::Cell;
    use std::rc::Rc;

    let server = server_returning_json().await;
    let mut cfg = cfg_for(&server, "primary", 1);
    cfg.max_concurrent = 1;
    let chain = fast_retry_chain(&[cfg]);
    let provider = &chain.providers()[0];

    for consult_cache in [true, false] {
        let (cache, _dir) = temp_cache();
        let held = provider.limiter().acquire().await;
        let renders = Cell::new(0);
        let prompt: Rc<str> = CONTENT.into();
        let render = || {
            renders.set(renders.get() + 1);
            Ok::<_, crate::llm::chain::ChainError>(prompt.clone())
        };
        let mut review = std::pin::pin!(chain.complete_with(
            SYSTEM,
            prompt.clone(),
            render,
            &cache,
            if consult_cache {
                Review::PreferCache
            } else {
                Review::Fresh
            },
            None
        ));
        assert!(futures::poll!(review.as_mut()).is_pending());
        assert_eq!(renders.get(), 0);
        assert_eq!(Rc::strong_count(&prompt), 1, "waiting retained the prompt");

        let key = provider.cache_key(&cache, SYSTEM, CONTENT);
        cache.put(&key, &json!({"issues":[]})).unwrap();
        drop(held);
        let served = review.await.unwrap();
        assert!(
            !served.from_cache,
            "a later cache write must not replace a queued request"
        );
        assert_eq!(served.key, key);
        assert_eq!(renders.get(), 1);
    }
    assert_eq!(request_count(&server).await, 2);
}

#[tokio::test]
async fn immediate_failover_reuses_the_rendered_prompt() {
    use std::cell::Cell;
    let head = server_failing_with(500).await;
    let tail = server_returning_json().await;
    let chain = fast_retry_chain(&[cfg_for(&head, "a", 1), cfg_for(&tail, "b", 1)]);
    let (cache, _dir) = temp_cache();
    for _ in 0..2 {
        let renders = Cell::new(0);
        let render = || {
            renders.set(renders.get() + 1);
            Ok::<_, crate::llm::chain::ChainError>(CONTENT)
        };
        let served = chain
            .complete_with(
                SYSTEM,
                render().unwrap(),
                render,
                &cache,
                Review::PreferCache,
                None,
            )
            .await
            .unwrap();
        assert_eq!(served.provider, 1);
        assert_eq!(renders.get(), 1);
    }
    assert_eq!(request_count(&head).await, 1);
    assert_eq!(request_count(&tail).await, 2);
}

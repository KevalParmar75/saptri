use saptri_core::{ResearchWorkspace, SourceRecord};
use saptri_storage::SqliteStore;
use saptri_tools::search::{
    canonicalize_url, MojeekSearchBackend, SearchBackend, SearchErrorKind, SearchOutcome,
    SearchRequestOptions, SearchRouter, SearchScope, SearchStatus, SearxngSearchBackend,
    WikipediaSearchBackend,
};
use saptri_tools::{
    CrawlProvider, DirectHttpCrawler, FetchOptions, ToolContext, ToolRegistry, WorkerConfig,
    SubprocessWorkerCrawler,
};
use serde_json::json;
use std::sync::Arc;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_http_mock(
    status_line: &'static str,
    content_type: &'static str,
    body: String,
) -> String {
    spawn_http_mock_bytes(status_line, content_type, body.into_bytes(), vec![]).await
}

async fn spawn_http_mock_bytes(
    status_line: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
    extra_headers: Vec<(&'static str, String)>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let mut hdr = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (k, v) in extra_headers {
                hdr.push_str(&format!("{k}: {v}\r\n"));
            }
            hdr.push_str("\r\n");
            let _ = socket.write_all(hdr.as_bytes()).await;
            let _ = socket.write_all(&body).await;
            let _ = socket.shutdown().await;
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn search_provider_success_sets_metadata_and_status() {
    let working_mojeek = spawn_http_mock(
        "200 OK",
        "text/html",
        r#"<html><body><ul class="results-standard"><li><a class="title" href="https://tokio.rs">Tokio Official Site</a><p class="s">Asynchronous runtime for Rust.</p></li></ul></body></html>"#
            .to_string(),
    )
    .await;

    let router = SearchRouter::new(vec![Arc::new(MojeekSearchBackend::with_endpoint(
        working_mojeek,
    ))]);

    let outcome = router.search("rust tokio", 5).await;
    assert_eq!(outcome.status(), SearchStatus::Success);
    match outcome {
        SearchOutcome::Success {
            providers,
            results,
            diagnostics,
        } => {
            assert_eq!(providers, vec!["mojeek"]);
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].url, "https://tokio.rs");
            assert_eq!(results[0].source_provider, "mojeek");
            assert!(!results[0].retrieved_at.is_empty());
            assert_eq!(diagnostics[0].outcome, "success");
        }
        other => panic!("expected Success, got {other:?}"),
    }

    assert!(!SearxngSearchBackend::new(None).is_configured());
}

#[tokio::test]
async fn search_provider_partial_failure_is_marked_partial() {
    let broken_mojeek = spawn_http_mock(
        "401 Unauthorized",
        "text/html",
        "<html><body>Unauthorized</body></html>".to_string(),
    )
    .await;
    let working_searxng = spawn_http_mock(
        "200 OK",
        "application/json",
        json!({
            "results": [
                {
                    "title": "Tokio Official Site",
                    "url": "https://tokio.rs",
                    "content": "Asynchronous runtime for Rust."
                }
            ]
        })
        .to_string(),
    )
    .await;

    let router = SearchRouter::new(vec![
        Arc::new(MojeekSearchBackend::with_endpoint(broken_mojeek)),
        Arc::new(SearxngSearchBackend::with_endpoint(working_searxng)),
    ]);

    let outcome = router.search("rust tokio", 5).await;
    assert_eq!(outcome.status(), SearchStatus::Partial);
    match outcome {
        SearchOutcome::Partial {
            providers,
            results,
            diagnostics,
        } => {
            assert_eq!(providers, vec!["searxng"]);
            assert_eq!(results.len(), 1);
            assert_eq!(diagnostics[0].outcome, "auth_failed");
            assert_eq!(diagnostics[1].outcome, "success");
        }
        other => panic!("expected Partial, got {other:?}"),
    }
}

#[tokio::test]
async fn search_distinguishes_empty_from_errors_and_never_substitutes_wikipedia() {
    let empty_searxng = spawn_http_mock(
        "200 OK",
        "application/json",
        json!({ "results": [] }).to_string(),
    )
    .await;
    let router = SearchRouter::new(vec![Arc::new(SearxngSearchBackend::with_endpoint(
        empty_searxng,
    ))]);
    let outcome = router.search("xyznonexistentterm999", 5).await;
    assert_eq!(outcome.status(), SearchStatus::Empty);
    assert!(matches!(outcome, SearchOutcome::Empty { .. }));

    // When general web search fails, Wikipedia MUST NOT be silently substituted!
    let failed_mojeek =
        spawn_http_mock("500 Internal Server Error", "text/plain", "boom".into()).await;
    let working_wiki = spawn_http_mock(
        "200 OK",
        "application/json",
        json!({ "query": { "search": [{ "title": "Rust", "snippet": "Lang" }] } }).to_string(),
    )
    .await;
    let isolated_router = SearchRouter::new(vec![
        Arc::new(MojeekSearchBackend::with_endpoint(failed_mojeek)),
        Arc::new(WikipediaSearchBackend::with_endpoint(working_wiki.clone())),
    ]);
    let general_outcome = isolated_router.search("software companies", 5).await;
    assert_eq!(general_outcome.status(), SearchStatus::Error);
    assert!(general_outcome
        .diagnostics()
        .iter()
        .any(|d| d.provider == "wikipedia" && d.outcome == "excluded_reference_tier"));

    // Explicit reference scope still works when explicitly requested
    let ref_router = SearchRouter::new(vec![Arc::new(WikipediaSearchBackend::with_endpoint(
        working_wiki,
    ))]);
    let ref_outcome = ref_router
        .search_with_options(
            "Rust",
            5,
            SearchRequestOptions {
                scope: SearchScope::Reference,
                ..Default::default()
            },
        )
        .await;
    assert_eq!(ref_outcome.status(), SearchStatus::Success);
}

#[tokio::test]
async fn search_reports_provider_failures_and_malformed_responses() {
    let rate_limited = spawn_http_mock(
        "429 Too Many Requests",
        "text/plain",
        "rate limit exceeded".to_string(),
    )
    .await;
    let malformed =
        spawn_http_mock("200 OK", "application/json", "not-valid-json{".to_string()).await;
    let missing_field =
        spawn_http_mock("200 OK", "application/json", r#"{"ok":true}"#.to_string()).await;

    let router = SearchRouter::new(vec![
        Arc::new(MojeekSearchBackend::with_endpoint(rate_limited)),
        Arc::new(WikipediaSearchBackend::with_endpoint(malformed)),
        Arc::new(SearxngSearchBackend::with_endpoint(missing_field)),
    ]);

    let outcome = router
        .search_with_options(
            "rust",
            3,
            SearchRequestOptions {
                scope: SearchScope::All,
                ..Default::default()
            },
        )
        .await;
    assert_eq!(outcome.status(), SearchStatus::Error);
    match outcome {
        SearchOutcome::Error { diagnostics } => {
            assert_eq!(diagnostics.len(), 3);
            assert_eq!(diagnostics[0].outcome, SearchErrorKind::RateLimited.as_str());
            assert_eq!(diagnostics[1].outcome, SearchErrorKind::ParseError.as_str());
            assert_eq!(
                diagnostics[2].outcome,
                SearchErrorKind::InvalidResponse.as_str()
            );
        }
        other => panic!("expected Error, got {other:?}"),
    }
}

#[tokio::test]
async fn duplicate_search_results_are_removed_via_canonical_url() {
    let mojeek = spawn_http_mock(
        "200 OK",
        "text/html",
        r#"<html><body><ul class="results-standard"><li><a class="title" href="https://www.acme.ai/services/?utm_source=google#top">Acme AI</a><p class="s">First result</p></li></ul></body></html>"#
            .to_string(),
    )
    .await;
    let searxng = spawn_http_mock(
        "200 OK",
        "application/json",
        json!({
            "results": [
                {
                    "title": "Acme AI Duplicate",
                    "url": "https://acme.ai/services",
                    "content": "Duplicate canonical"
                },
                {
                    "title": "Beta Systems",
                    "url": "https://beta.example.com/about",
                    "content": "Distinct domain"
                }
            ]
        })
        .to_string(),
    )
    .await;

    assert_eq!(
        canonicalize_url("https://www.acme.ai/services/?utm_source=google#top"),
        canonicalize_url("https://acme.ai/services")
    );

    let router = SearchRouter::new(vec![
        Arc::new(MojeekSearchBackend::with_endpoint(mojeek)),
        Arc::new(SearxngSearchBackend::with_endpoint(searxng)),
    ]);

    let outcome = router.search("acme ai", 10).await;
    match outcome {
        SearchOutcome::Success { results, .. } => {
            assert_eq!(results.len(), 2);
            assert_eq!(results[0].source_provider, "mojeek");
            assert_eq!(results[1].source_provider, "searxng");
        }
        other => panic!("expected Success, got {other:?}"),
    }
}

#[tokio::test]
async fn fetch_handles_redirects_canonical_urls_404s_and_repeated_failures() {
    let final_page = spawn_http_mock(
        "200 OK",
        "text/html",
        "<html><head><title>Final Landing</title><meta name=\"description\" content=\"Official summary\"><link rel=\"canonical\" href=\"https://example.org/final\"></head><body><h1>Main Heading</h1><p>Verified page body.</p></body></html>".to_string(),
    )
    .await;
    let redirect_src = spawn_http_mock_bytes(
        "302 Found",
        "text/plain",
        Vec::new(),
        vec![("Location", format!("{final_page}/redirected"))],
    )
    .await;

    let crawler = DirectHttpCrawler::new();
    let page = crawler
        .fetch(&redirect_src, &FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(page.title, "Final Landing");
    assert_eq!(page.description.as_deref(), Some("Official summary"));
    assert_eq!(
        page.canonical_url.as_deref(),
        Some("https://example.org/final")
    );
    assert_eq!(page.headings, vec!["Main Heading"]);
    assert!(page.url.ends_with("/redirected"));

    // Now verify 404 handling + skip repeated failed URL via FetchWebpageTool
    let not_found_url = spawn_http_mock(
        "404 Not Found",
        "text/html",
        "<html><head><title>Not Found</title></head><body>Missing</body></html>".to_string(),
    )
    .await;
    let dir = tempdir().unwrap();
    let _ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let sess = store
        .create_session("404 Test", dir.path().to_string_lossy(), None, None)
        .unwrap();
    let ctx = ToolContext {
        workspace_root: dir.path().to_path_buf(),
        session_id: sess.id.clone(),
        store: store.clone(),
    };
    let reg = ToolRegistry::with_builtins(None);
    let fetch_tool = reg.get("fetch_webpage").unwrap();

    let first = fetch_tool
        .execute_observed(&ctx, json!({ "url": not_found_url }))
        .await
        .unwrap();
    assert!(first.output.is_error);
    assert_eq!(first.status_label, "ERROR");
    assert!(first.output.content.contains("404"));

    let second = fetch_tool
        .execute_observed(&ctx, json!({ "url": not_found_url }))
        .await
        .unwrap();
    assert!(second.output.is_error);
    assert!(second.output.content.contains("Fetch skipped"));
}

#[tokio::test]
async fn fetch_handles_invalid_unicode_bytes_gracefully() {
    let invalid_utf8_html: Vec<u8> =
        b"<html><head><title>Bad\xff\xfePage</title></head><body><h1>Header</h1><p>Content \x80\x81 survived.</p></body></html>".to_vec();
    let bad_url =
        spawn_http_mock_bytes("200 OK", "text/html; charset=latin-1", invalid_utf8_html, vec![])
            .await;

    let crawler = DirectHttpCrawler::new();
    let page = crawler
        .fetch(&bad_url, &FetchOptions::default())
        .await
        .unwrap();
    assert!(page.partial);
    assert!(page
        .warning
        .as_deref()
        .unwrap_or("")
        .contains("non-UTF-8"));
    assert!(page.text.contains("Content"));
    assert!(page.text.contains("survived."));
}

#[tokio::test]
async fn scrapling_worker_sanitizes_unicode_output_cleanly() {
    let repo_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    if let WorkerConfig::Subprocess { program, args, .. } = WorkerConfig::discover(&repo_root, None)
    {
        let page_url = spawn_http_mock_bytes(
            "200 OK",
            "text/html",
            b"<html><head><title>Em\xe2\x80\x94Dash \xff\xfe Test</title></head><body><p>Unicode safe</p></body></html>".to_vec(),
            vec![],
        )
        .await;
        let crawler = SubprocessWorkerCrawler { program, args };
        let res = crawler.fetch(&page_url, &FetchOptions::default()).await;
        assert!(res.is_ok(), "worker fetch failed on invalid unicode: {res:?}");
    }
}

#[tokio::test]
async fn fetches_webpage_extracts_title_and_deduplicates_sources() {
    let page_url = spawn_http_mock(
        "200 OK",
        "text/html",
        "<html><head><title>ResearchOS Docs</title></head><body><h1>Hello</h1><p>Rust runtime details.</p></body></html>".to_string(),
    )
    .await;

    let crawler = DirectHttpCrawler::new();
    let page = crawler
        .fetch(&page_url, &FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(page.title, "ResearchOS Docs");
    assert!(page.text.contains("Rust runtime details."));

    let dir = tempdir().unwrap();
    let _ws = ResearchWorkspace::load(dir.path()).unwrap();
    let store = SqliteStore::open(dir.path().join("state.db")).unwrap();
    let sess = store
        .create_session("Dedup Test", dir.path().to_string_lossy(), None, None)
        .unwrap();

    for i in 0..2 {
        store
            .add_source(&SourceRecord {
                id: format!("s_{i}"),
                session_id: sess.id.clone(),
                url: format!("{page_url}/"),
                title: page.title.clone(),
                snippet: format!("snippet {i}"),
                fetched_at: chrono::Utc::now(),
                metadata: json!({}),
            })
            .unwrap();
    }
    let sources = store.list_sources(&sess.id).unwrap();
    assert_eq!(sources.len(), 1);
}

#[tokio::test]
#[ignore = "requires live internet access"]
async fn manual_live_wikipedia_search_and_example_fetch() {
    let router = SearchRouter::new(vec![Arc::new(WikipediaSearchBackend::default())]);
    let outcome = router
        .search_with_options(
            "Rust programming language",
            3,
            SearchRequestOptions {
                scope: SearchScope::Reference,
                ..Default::default()
            },
        )
        .await;
    match outcome {
        SearchOutcome::Success { results, .. } => {
            assert!(!results.is_empty());
        }
        other => panic!("live search failed: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "requires live internet access and local .toolchain/obscura"]
async fn manual_live_obscura_duckduckgo_search_and_fetch() {
    let obs = saptri_tools::discover_obscura_binary()
        .expect("obscura binary should be installed in .toolchain/obscura");
    assert!(obs.exists());

    let crawler = DirectHttpCrawler::new();
    let results = crawler
        .search_engine("duckduckgo", "best rust async runtime tokio", 5)
        .await
        .expect("duckduckgo search should succeed with Obscura fallback");
    assert!(!results.is_empty(), "expected non-empty duckduckgo results");
    assert!(!results[0].url.is_empty());

    let page = crawler
        .fetch("https://example.com", &FetchOptions::default())
        .await
        .expect("fetch example.com should succeed");
    assert!(page.title.contains("Example"));
}

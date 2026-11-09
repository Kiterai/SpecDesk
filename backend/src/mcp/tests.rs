use super::*;

struct Fixture {
    app: App,
    headers: HeaderMap,
}
fn fixture() -> Fixture {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    db.execute("INSERT INTO users(id,name,email,password) VALUES('member','member','member@example.test','hash')",[]).unwrap();
    db.execute(
        "INSERT INTO sessions VALUES(?,'member',?)",
        params![digest("cookie"), now() + 100_000],
    )
    .unwrap();
    let snapshot = LoroDoc::new().export(ExportMode::Snapshot).unwrap();
    for (pid, did, sid, iid) in [
        ("p", "d", "s", "i"),
        ("other-p", "other-d", "other-s", "other-i"),
    ] {
        db.execute("INSERT INTO projects VALUES(?,?)", params![pid, pid])
            .unwrap();
        db.execute(
            "INSERT INTO developments VALUES(?,?,?,1)",
            params![did, pid, did],
        )
        .unwrap();
        db.execute(
            "INSERT INTO specs VALUES(?,?,?,'# 本文🙂',?,1)",
            params![sid, pid, sid, snapshot],
        )
        .unwrap();
        db.execute(
            "INSERT INTO development_specs VALUES(?,?,1)",
            params![did, sid],
        )
        .unwrap();
        db.execute(
            "INSERT INTO implementations VALUES(?,?,'in_progress',1,NULL,'member',NULL)",
            params![iid, did],
        )
        .unwrap();
        db.execute(
            "INSERT INTO implementation_specs SELECT ?,id,title,body,updated FROM specs WHERE id=?",
            params![iid, sid],
        )
        .unwrap();
        db.execute(
            "INSERT INTO assets VALUES(?,?,?,?)",
            params![format!("a-{sid}"), sid, "image.png", b"image".as_slice()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO implementation_assets VALUES(?,?,?,?)",
            params![iid, format!("a-{sid}"), "image.png", b"image".as_slice()],
        )
        .unwrap();
    }
    db.execute("INSERT INTO members VALUES('p','member')", [])
        .unwrap();
    db.execute(
        "INSERT INTO workers(id,development_id,name,key_hash,created,revoked) VALUES('w','d','agent',?,1,NULL)",
        [digest("test-worker-key")],
    )
    .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        "Bearer test-worker-key".parse().unwrap(),
    );
    headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    headers.insert(
        header::ACCEPT,
        "application/json, text/event-stream".parse().unwrap(),
    );
    headers.insert("mcp-protocol-version", PROTOCOL.parse().unwrap());
    Fixture {
        app: App {
            db: Arc::new(Mutex::new(db)),
            rooms: Default::default(),
            presence: Default::default(),
            cursors: Default::default(),
            rates: Default::default(),
        },
        headers,
    }
}
async fn decode(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}
async fn send(f: &Fixture, value: Value) -> (StatusCode, Value) {
    decode(
        handle(
            State(f.app.clone()),
            f.headers.clone(),
            Bytes::from(value.to_string()),
        )
        .await,
    )
    .await
}
async fn invoke(f: &Fixture, name: &str, args: Value) -> Value {
    let (status,value)=send(f,json!({"jsonrpc":"2.0","id":"tool-call","method":"tools/call","params":{"name":name,"arguments":args}})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["id"], "tool-call");
    value
}

#[tokio::test]
async fn worker_permissions_filter_tools_and_are_enforced_on_direct_tool_calls() {
    let f = fixture();
    f.app
        .db()
        .execute("UPDATE workers SET permissions='[]' WHERE id='w'", [])
        .unwrap();
    let (_, result) = send(&f, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).await;
    let names: Vec<_> = result["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"create_review_request"));
    assert!(!names.contains(&"complete_implementation"));
    assert_eq!(
        invoke(
            &f,
            "complete_implementation",
            json!({"implementation_id":"i"})
        )
        .await["result"]["structuredContent"]["status"],
        403
    );
    assert_eq!(
        invoke(
            &f,
            "create_review_request",
            json!({"implementation_id":"i","title":"x","body":""})
        )
        .await["result"]["structuredContent"]["status"],
        403
    );
    f.app
        .db()
        .execute(
            "UPDATE workers SET permissions='[\"review\"]' WHERE id='w'",
            [],
        )
        .unwrap();
    assert_eq!(
        invoke(
            &f,
            "create_review_request",
            json!({"implementation_id":"i","title":"x","body":""})
        )
        .await["result"]["isError"],
        false
    );
    assert_eq!(
        invoke(
            &f,
            "complete_implementation",
            json!({"implementation_id":"i"})
        )
        .await["result"]["structuredContent"]["status"],
        403
    );
}

#[tokio::test]
async fn initialization_negotiates_protocol_without_creating_a_session() {
    let f = fixture();
    for (version, expected) in [
        (PROTOCOL, PROTOCOL),
        ("2025-06-18", "2025-06-18"),
        ("unknown", PROTOCOL),
    ] {
        let response=handle(State(f.app.clone()),f.headers.clone(),Bytes::from(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"test-client","version":"1"}}}).to_string())).await;
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!response.headers().contains_key("mcp-session-id"));
        let (status, row) = decode(response).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(row["result"]["protocolVersion"], expected);
        assert!(row["result"]["capabilities"]["tools"].is_object());
    }
}
#[tokio::test]
async fn tool_catalog_exposes_only_scoped_worker_operations() {
    let f = fixture();
    let (_, row) = send(&f, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).await;
    let tools = row["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 18);
    let (_, meta) = send(
        &f,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":{"trace":"test"}}}),
    )
    .await;
    assert_eq!(meta["result"]["tools"].as_array().unwrap().len(), 18);
    for forbidden in [
        "start_implementation",
        "approve_review",
        "create_worker",
        "edit_spec",
    ] {
        assert!(!tools.iter().any(|tool| tool["name"] == forbidden));
    }
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool["name"] == "complete_implementation")
            .unwrap()["annotations"]["destructiveHint"],
        true
    );
    let row = invoke(&f, "get_development", json!({})).await;
    assert_eq!(row["result"]["structuredContent"]["id"], "d");
    assert_eq!(row["result"]["isError"], false);
    let text = row["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        row["result"]["structuredContent"]
    );
}

#[tokio::test]
async fn provisional_mcp_crud_is_scoped_audited_and_available_without_review_or_complete() {
    let f = fixture();
    f.app
        .db()
        .execute("UPDATE workers SET permissions='[]' WHERE id='w'", [])
        .unwrap();
    let created = invoke(
        &f,
        "create_provisional_spec",
        json!({"title":"draft","body":"first"}),
    )
    .await;
    assert_eq!(created["result"]["isError"], false);
    let row = &created["result"]["structuredContent"];
    let sid = row["id"].as_str().unwrap();
    assert_eq!(row["body"], "first");
    assert_eq!(
        invoke(&f, "list_provisional_specs", json!({})).await["result"]["structuredContent"][0]["id"],
        sid
    );
    let updated = invoke(
        &f,
        "update_provisional_spec",
        json!({"spec_id":sid,"expected_updated":row["updated"],"body":"second","title":"renamed"}),
    )
    .await;
    assert_eq!(updated["result"]["isError"], false);
    let next = &updated["result"]["structuredContent"];
    assert_eq!(next["title"], "renamed");
    assert_eq!(next["body"], "second");
    assert_eq!(
        invoke(
            &f,
            "update_provisional_spec",
            json!({"spec_id":sid,"expected_updated":row["updated"],"body":"stale"})
        )
        .await["result"]["structuredContent"]["status"],
        409
    );
    assert_eq!(
        invoke(&f, "get_provisional_spec", json!({"spec_id":"other-s"})).await["result"]["structuredContent"]
            ["status"],
        403
    );
    assert_eq!(
        invoke(&f, "get_provisional_spec_history", json!({"spec_id":"s"})).await["result"]["structuredContent"]
            ["status"],
        403
    );
    let history = invoke(&f, "get_provisional_spec_history", json!({"spec_id":sid})).await;
    assert!(
        history["result"]["structuredContent"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["user_name"] == "agent")
    );
    let ending = invoke(
        &f,
        "get_implementation_completion_diff",
        json!({"implementation_id":"i"}),
    )
    .await;
    assert_eq!(ending["result"]["structuredContent"]["status"], 409);
    assert_eq!(
        invoke(
            &f,
            "delete_provisional_spec",
            json!({"spec_id":sid,"expected_updated":next["updated"]})
        )
        .await["result"]["isError"],
        false
    );
    assert_eq!(
        invoke(&f, "get_provisional_spec", json!({"spec_id":sid})).await["result"]["structuredContent"]
            ["status"],
        403
    );
}

#[tokio::test]
async fn oversized_binary_content_is_rejected_without_returning_partial_data() {
    let response = vec![0u8; MAX_UPLOAD + 1].into_response();
    let error = binary_result(response, "specdesk://assets/test".into(), true)
        .await
        .unwrap_err();
    assert_eq!(error.0, StatusCode::PAYLOAD_TOO_LARGE);
}
#[tokio::test]
async fn tool_reads_enforce_scope_and_return_frozen_diff_and_images() {
    let f = fixture();
    assert_eq!(
        invoke(&f, "get_spec", json!({"spec_id":"s"})).await["result"]["structuredContent"]["body"],
        "# 本文🙂"
    );
    for (name, args) in [
        ("get_spec", json!({"spec_id":"other-s"})),
        ("get_implementation", json!({"implementation_id":"other-i"})),
        (
            "get_implementation_diff",
            json!({"implementation_id":"other-i"}),
        ),
        ("get_spec_image", json!({"asset_id":"a-other-s"})),
        (
            "get_implementation_image",
            json!({"implementation_id":"other-i","asset_id":"a-other-s"}),
        ),
    ] {
        let row = invoke(&f, name, args).await;
        assert_eq!(row["result"]["isError"], true);
        assert_eq!(row["result"]["structuredContent"]["status"], 403);
    }
    let row = invoke(
        &f,
        "get_implementation_diff",
        json!({"implementation_id":"i"}),
    )
    .await;
    assert_eq!(row["result"]["structuredContent"]["initial"], true);
    assert_eq!(
        row["result"]["structuredContent"]["specs"][0]["change"],
        "added"
    );
    for (name, args) in [
        ("get_spec_image", json!({"asset_id":"a-s"})),
        (
            "get_implementation_image",
            json!({"implementation_id":"i","asset_id":"a-s"}),
        ),
    ] {
        let row = invoke(&f, name, args).await;
        assert_eq!(row["result"]["content"][0]["type"], "image");
        assert_eq!(
            row["result"]["content"][0]["data"],
            STANDARD.encode("image")
        );
    }
}
#[tokio::test]
async fn review_and_completion_tools_reuse_business_rules_and_attachment_auth() {
    let f = fixture();
    let row=invoke(&f,"create_review_request",json!({"implementation_id":"i","title":"確認","body":"# 内容","attachments":[{"name":"資料.txt","data":STANDARD.encode("添付")}]})).await;
    let rid = row["result"]["structuredContent"]["id"].as_str().unwrap();
    let row = invoke(&f, "get_review", json!({"review_id":rid})).await;
    assert_eq!(row["result"]["structuredContent"]["created_by"], "agent");
    let fid = row["result"]["structuredContent"]["attachments"][0]["id"]
        .as_str()
        .unwrap();
    let file = invoke(&f, "get_review_attachment", json!({"file_id":fid})).await;
    assert_eq!(
        file["result"]["content"][0]["resource"]["blob"],
        STANDARD.encode("添付")
    );
    assert_eq!(
        invoke(
            &f,
            "complete_implementation",
            json!({"implementation_id":"i"})
        )
        .await["result"]["structuredContent"]["ok"],
        true
    );
    assert_eq!(
        invoke(&f, "get_review", json!({"review_id":rid})).await["result"]["structuredContent"]["status"],
        "closed"
    );
    assert_eq!(
        invoke(
            &f,
            "complete_implementation",
            json!({"implementation_id":"i"})
        )
        .await["result"]["isError"],
        true
    );
}
#[tokio::test]
async fn notifications_are_accepted_without_running_tools_and_request_ids_are_preserved() {
    let f = fixture();
    for method in ["notifications/initialized", "notifications/cancelled"] {
        assert_eq!(
            send(&f, json!({"jsonrpc":"2.0","method":method,"params":{}})).await,
            (StatusCode::ACCEPTED, Value::Null)
        );
    }
    assert_eq!(send(&f,json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"complete_implementation","arguments":{"implementation_id":"i"}}})).await.0,StatusCode::ACCEPTED);
    assert_eq!(
        invoke(&f, "get_implementation", json!({"implementation_id":"i"})).await["result"]["structuredContent"]
            ["status"],
        "in_progress"
    );
    for id in [json!(0), json!("request-id")] {
        let (_, row) = send(&f, json!({"jsonrpc":"2.0","id":id,"method":"ping"})).await;
        assert_eq!(row["id"], id);
        assert_eq!(row["result"], json!({}));
    }
}
#[tokio::test]
async fn malformed_messages_and_tool_arguments_are_protocol_errors_not_mutations() {
    let f = fixture();
    let (status, row) = decode(
        handle(
            State(f.app.clone()),
            f.headers.clone(),
            Bytes::from_static(b"{"),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(row["error"]["code"], -32700);
    for value in [
        json!([]),
        json!({"jsonrpc":"1.0","id":1,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":null,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":1,"method":"ping","params":[]}),
    ] {
        assert_eq!(send(&f, value).await.1["error"]["code"], -32600);
    }
    assert_eq!(
        send(&f, json!({"jsonrpc":"2.0","id":1,"method":"missing"}))
            .await
            .1["error"]["code"],
        -32601
    );
    for (name, args) in [
        ("unknown", json!({})),
        ("get_spec", json!({})),
        ("get_spec", json!({"spec_id":false})),
        ("get_development", json!({"development_id":"other-d"})),
        (
            "complete_implementation",
            json!({"implementation_id":"i","user_id":"member"}),
        ),
        (
            "create_review_request",
            json!({"implementation_id":"i","title":"x","body":"","attachments":[{"name":"x"}]}),
        ),
    ] {
        assert_eq!(invoke(&f, name, args).await["error"]["code"], -32602);
    }
}
#[tokio::test]
async fn bearer_auth_is_required_on_every_request_and_revocation_takes_effect() {
    let f = fixture();
    let mut headers = f.headers.clone();
    headers.remove(header::AUTHORIZATION);
    headers.insert(header::COOKIE, "session=cookie".parse().unwrap());
    let response = handle(State(f.app.clone()), headers, Bytes::from_static(b"{}")).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));
    f.app
        .db()
        .execute("UPDATE workers SET revoked=1 WHERE id='w'", [])
        .unwrap();
    assert_eq!(
        send(&f, json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}
#[tokio::test]
async fn streamable_http_headers_origins_and_unsupported_streams_are_validated() {
    let f = fixture();
    for (header, value, expected) in [
        (
            header::CONTENT_TYPE,
            "text/plain",
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            header::ACCEPT,
            "application/json",
            StatusCode::NOT_ACCEPTABLE,
        ),
        (
            header::ACCEPT,
            "application/json, text/event-stream;q=0",
            StatusCode::NOT_ACCEPTABLE,
        ),
        (
            header::ORIGIN,
            "https://evil.example",
            StatusCode::FORBIDDEN,
        ),
        (
            axum::http::HeaderName::from_static("mcp-protocol-version"),
            "unsupported",
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let mut headers = f.headers.clone();
        headers.insert(header, value.parse().unwrap());
        assert_eq!(
            handle(State(f.app.clone()), headers, Bytes::from_static(b"{}"))
                .await
                .status(),
            expected
        );
    }
    let response = unsupported(State(f.app.clone()), f.headers.clone()).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[header::ALLOW], "POST");
    let mut headers = f.headers.clone();
    headers.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
    assert_eq!(
        unsupported(State(f.app.clone()), headers).await.status(),
        StatusCode::FORBIDDEN
    );
}

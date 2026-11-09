use super::*;
use axum::body::{Bytes, to_bytes};

#[cfg(test)]
mod tests;

const PROTOCOL: &str = "2025-11-25";
const VERSIONS: [&str; 2] = [PROTOCOL, "2025-06-18"];

fn json_response(status: StatusCode, value: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(value)).into_response()
}
fn rpc_error(status: StatusCode, id: Value, code: i32, message: &str) -> Response {
    json_response(
        status,
        json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}),
    )
}
fn check_access(app: &App, headers: &HeaderMap) -> AppResult<()> {
    if let Some(origin) = headers.get(header::ORIGIN)
        && origin.to_str().ok()
            != Some(env("PUBLIC_URL", "http://localhost:8080").trim_end_matches('/'))
    {
        return Err(forbidden());
    }
    workflow::worker(app, headers)?;
    Ok(())
}
fn access_error(error: AppError) -> Response {
    let mut response = error.into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    if response.status() == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            axum::http::HeaderValue::from_static("Bearer realm=\"SpecDesk worker\""),
        );
    }
    response
}
pub(super) async fn unsupported(State(app): State<App>, headers: HeaderMap) -> Response {
    if let Err(error) = check_access(&app, &headers) {
        return access_error(error);
    }
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "POST"), (header::CACHE_CONTROL, "no-store")],
    )
        .into_response()
}
fn accepts(headers: &HeaderMap, kind: &str) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(','))
        .any(|part| {
            let mut parts = part.split(';');
            parts
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case(kind))
                && !parts.any(|parameter| {
                    parameter
                        .trim()
                        .strip_prefix("q=")
                        .and_then(|q| q.parse::<f32>().ok())
                        .is_some_and(|q| q == 0.0)
                })
        })
}
fn id_schema() -> Value {
    json!({"type":"string","minLength":1,"maxLength":200})
}
fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn tool(name: &str, description: &str, schema: Value, read_only: bool, destructive: bool) -> Value {
    json!({"name":name,"description":description,"inputSchema":schema,"annotations":{"readOnlyHint":read_only,"destructiveHint":destructive,"idempotentHint":read_only,"openWorldHint":false}})
}
fn tools() -> Vec<Value> {
    let files = json!({"type":"array","maxItems":10,"items":object(json!({"name":id_schema(),"data":{"type":"string","description":"ファイル内容のBase64。添付合計5MiBまで。"}}),&["name","data"])});
    vec![
        tool(
            "list_provisional_specs",
            "登録先の開発の暫定仕様書一覧を取得する。",
            object(json!({}), &[]),
            true,
            false,
        ),
        tool(
            "get_provisional_spec",
            "暫定仕様書の本文・タイトル・updated・画像を取得する。",
            object(json!({"spec_id":id_schema()}), &["spec_id"]),
            true,
            false,
        ),
        tool(
            "get_provisional_spec_history",
            "暫定仕様書の編集者・日時・差分付き履歴を取得する。",
            object(json!({"spec_id":id_schema()}), &["spec_id"]),
            true,
            false,
        ),
        tool(
            "create_provisional_spec",
            "登録先の開発に暫定仕様書を作成する。通常仕様書は変更しない。",
            object(
                json!({"title":id_schema(),"body":{"type":"string"}}),
                &["title", "body"],
            ),
            false,
            false,
        ),
        tool(
            "update_provisional_spec",
            "暫定仕様書を更新する。expected_updatedは直前の取得値。競合時は再取得する。title・bodyの少なくとも一方を指定。",
            object(
                json!({"spec_id":id_schema(),"expected_updated":{"type":"integer"},"title":id_schema(),"body":{"type":"string"}}),
                &["spec_id", "expected_updated"],
            ),
            false,
            true,
        ),
        tool(
            "delete_provisional_spec",
            "暫定仕様書を削除する。expected_updatedは直前の取得値。保存済み実装スナップショットは残る。",
            object(
                json!({"spec_id":id_schema(),"expected_updated":{"type":"integer"}}),
                &["spec_id", "expected_updated"],
            ),
            false,
            true,
        ),
        tool(
            "get_implementation_completion_diff",
            "完了した実装の開始時→完了時の暫定仕様書diffを取得する。",
            object(
                json!({"implementation_id":id_schema()}),
                &["implementation_id"],
            ),
            true,
            false,
        ),
        tool(
            "get_implementation_end_image",
            "実装完了時に保存した暫定仕様書の画像を取得する。",
            object(
                json!({"implementation_id":id_schema(),"asset_id":id_schema()}),
                &["implementation_id", "asset_id"],
            ),
            true,
            false,
        ),
        tool(
            "get_development",
            "登録先の開発、現在の仕様書本文、実装一覧を取得する。進行中の実装IDはここで確認する。",
            object(json!({}), &[]),
            true,
            false,
        ),
        tool(
            "get_spec",
            "登録先の開発が現在参照する仕様書の本文と画像一覧を取得する。実装対象の確定版はget_implementationを使う。",
            object(json!({"spec_id":id_schema()}), &["spec_id"]),
            true,
            false,
        ),
        tool(
            "get_implementation",
            "実装の状態、反映開始時点の仕様書、保存画像一覧、レビュー一覧を取得する。",
            object(
                json!({"implementation_id":id_schema()}),
                &["implementation_id"],
            ),
            true,
            false,
        ),
        tool(
            "get_implementation_diff",
            "同じ開発の前回の反映開始時点から今回の反映開始時点までの仕様書diffと画像の追加・変更・削除を取得する。初回は全仕様を追加として返す。",
            object(
                json!({"implementation_id":id_schema()}),
                &["implementation_id"],
            ),
            true,
            false,
        ),
        tool(
            "get_spec_image",
            "現在参照中の通常仕様書、または登録先の開発の暫定仕様書の画像を取得する。",
            object(json!({"asset_id":id_schema()}), &["asset_id"]),
            true,
            false,
        ),
        tool(
            "get_implementation_image",
            "実装の反映開始時点に保存した画像を取得する。",
            object(
                json!({"implementation_id":id_schema(),"asset_id":id_schema()}),
                &["implementation_id", "asset_id"],
            ),
            true,
            false,
        ),
        tool(
            "create_review_request",
            "進行中の実装にレビューを要求する。ユーザに確認が必要なときに使う。本文はMarkdown・2MiBまで、添付は10件・合計5MiBまで。",
            object(
                json!({"implementation_id":id_schema(),"title":id_schema(),"body":{"type":"string"},"attachments":files}),
                &["implementation_id", "title", "body"],
            ),
            false,
            false,
        ),
        tool(
            "get_review",
            "レビュー要求の本文、オープン/クローズ状態、承認/差し戻しの回答、添付一覧を取得する。ワーカーはレビューに回答できない。",
            object(json!({"review_id":id_schema()}), &["review_id"]),
            true,
            false,
        ),
        tool(
            "get_review_attachment",
            "レビュー要求または回答の添付ファイルを取得する。内容はBase64の埋め込みリソースとして返す。",
            object(json!({"file_id":id_schema()}), &["file_id"]),
            true,
            false,
        ),
        tool(
            "complete_implementation",
            "実際の実装作業が完了した場合のみ呼ぶ。実装を完了にし、未回答のレビュー要求もクローズする。仕様書の反映開始やレビュー承認の代わりに使わない。",
            object(
                json!({"implementation_id":id_schema()}),
                &["implementation_id"],
            ),
            false,
            true,
        ),
    ]
}
fn valid(value: &Value, schema: &Value) -> bool {
    match schema["type"].as_str() {
        Some("integer") => value.as_i64().is_some(),
        Some("object") => value.as_object().is_some_and(|map| {
            let properties = &schema["properties"];
            schema["required"].as_array().is_none_or(|required| {
                required
                    .iter()
                    .all(|key| key.as_str().is_some_and(|key| map.contains_key(key)))
            }) && map.iter().all(|(key, value)| {
                properties
                    .get(key)
                    .is_some_and(|schema| valid(value, schema))
            })
        }),
        Some("array") => value.as_array().is_some_and(|items| {
            schema["maxItems"]
                .as_u64()
                .is_none_or(|max| items.len() <= max as usize)
                && items.iter().all(|item| valid(item, &schema["items"]))
        }),
        Some("string") => value.as_str().is_some_and(|s| {
            let length = if schema.get("minLength").is_some() || schema.get("maxLength").is_some() {
                s.chars().count()
            } else {
                0
            };
            schema["minLength"]
                .as_u64()
                .is_none_or(|min| length >= min as usize)
                && schema["maxLength"]
                    .as_u64()
                    .is_none_or(|max| length <= max as usize)
        }),
        _ => false,
    }
}
async fn binary_result(response: Response, uri: String, image: bool) -> AppResult<Value> {
    let data = to_bytes(response.into_body(), MAX_UPLOAD)
        .await
        .map_err(|_| {
            AppError(
                StatusCode::PAYLOAD_TOO_LARGE,
                "MCPで返せるファイルは8MiBまでです。HTTPの画像・添付取得APIを使用してください"
                    .into(),
            )
        })?;
    let data = STANDARD.encode(data);
    let mime = if image {
        "image/png"
    } else {
        "application/octet-stream"
    };
    let content = if image {
        json!({"type":"image","mimeType":mime,"data":data})
    } else {
        json!({"type":"resource","resource":{"uri":uri,"mimeType":mime,"blob":data}})
    };
    Ok(json!({"content":[content],"structuredContent":{"uri":uri,"mimeType":mime},"isError":false}))
}
async fn call(app: App, headers: HeaderMap, name: &str, args: Value) -> AppResult<Value> {
    let string = |key: &str| args[key].as_str().unwrap_or_default().to_string();
    let result = match name {
        "list_provisional_specs" => provisional::worker_list(State(app), headers).await?,
        "get_provisional_spec" => {
            provisional::worker_get(State(app), headers, Path(string("spec_id"))).await?
        }
        "get_provisional_spec_history" => {
            provisional::worker_history(State(app), headers, Path(string("spec_id"))).await?
        }
        "create_provisional_spec" => {
            provisional::worker_create(State(app), headers, Json(args)).await?
        }
        "update_provisional_spec" => {
            let sid = string("spec_id");
            provisional::worker_update(State(app), headers, Path(sid), Json(args)).await?
        }
        "delete_provisional_spec" => {
            let sid = string("spec_id");
            provisional::worker_delete(State(app), headers, Path(sid), Json(args)).await?
        }
        "get_implementation_completion_diff" => {
            workflow::completion_diff(State(app), headers, Path(string("implementation_id")))
                .await?
        }
        "get_implementation_end_image" => {
            let iid = string("implementation_id");
            let aid = string("asset_id");
            let response =
                workflow::end_asset(State(app), headers, Path((iid.clone(), aid.clone()))).await?;
            return binary_result(
                response,
                format!("specdesk://implementations/{iid}/end-assets/{aid}"),
                true,
            )
            .await;
        }
        "get_development" => workflow::worker_development(State(app), headers).await?,
        "get_spec" => workflow::worker_spec(State(app), headers, Path(string("spec_id"))).await?,
        "get_implementation" => {
            workflow::implementation(State(app), headers, Path(string("implementation_id"))).await?
        }
        "get_implementation_diff" => {
            workflow::implementation_diff(State(app), headers, Path(string("implementation_id")))
                .await?
        }
        "get_review" => workflow::review(State(app), headers, Path(string("review_id"))).await?,
        "create_review_request" => {
            let iid = string("implementation_id");
            workflow::review_create(State(app), headers, Path(iid), Json(args)).await?
        }
        "complete_implementation" => {
            workflow::complete(State(app), headers, Path(string("implementation_id"))).await?
        }
        "get_spec_image" => {
            let aid = string("asset_id");
            let response = workflow::worker_asset(State(app), headers, Path(aid.clone())).await?;
            return binary_result(response, format!("specdesk://assets/{aid}"), true).await;
        }
        "get_implementation_image" => {
            let iid = string("implementation_id");
            let aid = string("asset_id");
            let response = workflow::implementation_asset(
                State(app),
                headers,
                Path((iid.clone(), aid.clone())),
            )
            .await?;
            return binary_result(
                response,
                format!("specdesk://implementations/{iid}/assets/{aid}"),
                true,
            )
            .await;
        }
        "get_review_attachment" => {
            let fid = string("file_id");
            let response = workflow::review_file(State(app), headers, Path(fid.clone())).await?;
            return binary_result(response, format!("specdesk://review-files/{fid}"), false).await;
        }
        _ => return Err(bad("ツールがありません")),
    };
    Ok(
        json!({"content":[{"type":"text","text":result.0.to_string()}],"structuredContent":result.0,"isError":false}),
    )
}

pub(super) async fn handle(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(error) = check_access(&app, &headers) {
        return access_error(error);
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if !content_type.eq_ignore_ascii_case("application/json") {
        return rpc_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Value::Null,
            -32600,
            "Content-Type must be application/json",
        );
    }
    if !accepts(&headers, "application/json") || !accepts(&headers, "text/event-stream") {
        return rpc_error(
            StatusCode::NOT_ACCEPTABLE,
            Value::Null,
            -32600,
            "Accept must include application/json and text/event-stream",
        );
    }
    if let Some(version) = headers.get("mcp-protocol-version")
        && !version.to_str().ok().is_some_and(|v| VERSIONS.contains(&v))
    {
        return rpc_error(
            StatusCode::BAD_REQUEST,
            Value::Null,
            -32600,
            "Unsupported MCP-Protocol-Version",
        );
    }
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return rpc_error(StatusCode::BAD_REQUEST, Value::Null, -32700, "Parse error"),
    };
    let id = value.get("id").cloned();
    if !value.is_object()
        || value["jsonrpc"] != "2.0"
        || !value["method"].is_string()
        || value["method"].as_str() == Some("")
        || value.get("params").is_some_and(|p| !p.is_object())
        || id
            .as_ref()
            .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
    {
        return rpc_error(
            StatusCode::BAD_REQUEST,
            Value::Null,
            -32600,
            "Invalid Request",
        );
    }
    // Notifications (including initialized/cancelled) carry no response or state.
    let Some(id) = id else {
        return (StatusCode::ACCEPTED, [(header::CACHE_CONTROL, "no-store")]).into_response();
    };
    let params = value.get("params").cloned().unwrap_or(json!({}));
    let result = match value["method"].as_str().unwrap() {
        "initialize" => {
            let Some(version) = params["protocolVersion"].as_str() else {
                return rpc_error(StatusCode::OK, id, -32602, "protocolVersion is required");
            };
            if !params["capabilities"].is_object()
                || !params["clientInfo"].is_object()
                || !params["clientInfo"]["name"].is_string()
                || !params["clientInfo"]["version"].is_string()
            {
                return rpc_error(
                    StatusCode::OK,
                    id,
                    -32602,
                    "capabilities and clientInfo are required",
                );
            }
            json!({"protocolVersion":if VERSIONS.contains(&version) {version} else {PROTOCOL},"capabilities":{"tools":{}},"serverInfo":{"name":"SpecDesk","version":env!("CARGO_PKG_VERSION")},"instructions":"登録先の開発だけを操作できます。実装開始時の仕様書と前回からのdiffを確認し、実際の作業完了後にのみcomplete_implementationを呼んでください。"})
        }
        "ping" => json!({}),
        "tools/list" => {
            if !params.as_object().is_some_and(|p| {
                p.iter()
                    .all(|(key, value)| key == "_meta" && value.is_object())
            }) {
                return rpc_error(StatusCode::OK, id, -32602, "This tool list has no cursor");
            }
            let permissions = match workflow::worker_permissions(&app, &headers) {
                Ok(permissions) => permissions,
                Err(error) => return access_error(error),
            };
            let available: Vec<_> = tools()
                .into_iter()
                .filter(|tool| match tool["name"].as_str() {
                    Some("create_review_request") => permissions.iter().any(|p| p == "review"),
                    Some("complete_implementation") => permissions.iter().any(|p| p == "complete"),
                    _ => true,
                })
                .collect();
            json!({"tools":available})
        }
        "tools/call" => {
            if !params.as_object().is_some_and(|p| {
                p.keys()
                    .all(|key| ["name", "arguments", "_meta"].contains(&key.as_str()))
            }) || params.get("_meta").is_some_and(|meta| !meta.is_object())
            {
                return rpc_error(StatusCode::OK, id, -32602, "Invalid tools/call parameters");
            }
            let name = params["name"].as_str().unwrap_or("");
            let Some(tool) = tools().into_iter().find(|tool| tool["name"] == name) else {
                return rpc_error(StatusCode::OK, id, -32602, "Unknown tool");
            };
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            if !valid(&args, &tool["inputSchema"]) {
                return rpc_error(StatusCode::OK, id, -32602, "Invalid tool arguments");
            }
            match call(app, headers, name, args).await {
                Ok(result) => result,
                Err(error) => {
                    json!({"content":[{"type":"text","text":error.1}],"structuredContent":{"error":error.1,"status":error.0.as_u16()},"isError":true})
                }
            }
        }
        _ => return rpc_error(StatusCode::OK, id, -32601, "Method not found"),
    };
    json_response(
        StatusCode::OK,
        json!({"jsonrpc":"2.0","id":id,"result":result}),
    )
}

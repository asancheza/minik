use minik_json::Token;
use minik_mail::*;

#[test]
fn caller_storage_initializes_and_resets_large_mail_models() {
    use std::fmt::Write;

    let mut page = Box::<MessagePage>::new_uninit();
    let value = MessagePage::init_in(&mut page);
    value.items[0]
        .subject
        .write_str("previous subject")
        .unwrap();
    value.next.write_str("previous page").unwrap();
    value.len = 1;
    let value = MessagePage::init_in(&mut page);
    assert_eq!(value.len, 0);
    assert_eq!(value.next.as_str(), "");
    assert!(value.items.iter().all(|item| item.id.as_str().is_empty()
        && item.from.as_str().is_empty()
        && item.subject.as_str().is_empty()
        && item.snippet.as_str().is_empty()));

    let mut message = Box::<Message>::new_uninit();
    let value = Message::init_in(&mut message);
    value.summary.subject.write_str("previous message").unwrap();
    value.text.write_str("previous body").unwrap();
    let value = Message::init_in(&mut message);
    assert_eq!(value.summary.subject.as_str(), "");
    assert_eq!(value.text.as_str(), "");
}

fn parse(bytes: &[u8], run: impl FnOnce(minik_json::Value<'_, '_>)) {
    let mut tokens = [Token::EMPTY; JSON_TOKENS];
    let doc = document(bytes, &mut tokens).unwrap();
    run(doc.root());
}

#[test]
fn endpoint_and_pagination_are_bound_to_collection() {
    let prefix = "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages?";
    validate_next(
        Provider::Outlook,
        &(prefix.to_owned() + "$skip=24"),
        "mailFolders/inbox/messages",
    )
    .unwrap();
    for bad in [
        "http://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages?$skip=24",
        "https://graph.microsoft.com.evil.test/v1.0/me/mailFolders/inbox/messages?$skip=24",
        "https://graph.microsoft.com@evil.test/v1.0/me/mailFolders/inbox/messages?$skip=24",
        "https://graph.microsoft.com:443/v1.0/me/mailFolders/inbox/messages?$skip=24",
        "https://graph.microsoft.com/v1.0/me/mailFolders/other/messages?$skip=24",
        "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages?$skip=24#fragment",
        "https://graph.microsoft.com/v1.0/me/../users/other/messages?$skip=24",
    ] {
        assert_eq!(
            validate_next(Provider::Outlook, bad, "mailFolders/inbox/messages"),
            Err(Error::Endpoint)
        );
    }
}

#[test]
fn provider_models_empty_paging_and_strict_bounds() {
    let labels = (0..32)
        .map(|i| format!(r#"{{"id":"{i}","name":"Label {i}"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    parse(format!(r#"{{"labels":[{labels}]}}"#).as_bytes(), |v| {
        assert_eq!(folders(Provider::Gmail, v).unwrap().len, 32)
    });
    parse(br#"{"messages":[],"nextPageToken":"next+/=?"}"#, |v| {
        let p = summaries(Provider::Gmail, v, "messages").unwrap();
        assert_eq!(p.len, 0);
        assert_eq!(p.next.as_str(), "next+/=?");
    });
    let values = (0..13)
        .map(|i| format!(r#"{{"id":"{i}","subject":"","bodyPreview":""}}"#))
        .collect::<Vec<_>>()
        .join(",");
    parse(format!(r#"{{"value":[{values}]}}"#).as_bytes(), |v| {
        assert!(matches!(
            summaries(Provider::Outlook, v, "messages"),
            Err(Error::Limit)
        ))
    });
    parse(
        br#"{"value":[{"id":"inbox","displayName":"Inbox"}]}"#,
        |v| {
            let p = folders(Provider::Outlook, v).unwrap();
            assert_eq!(p.items[0].name.as_str(), "Inbox");
        },
    );
    let mut tokens = [Token::EMPTY; JSON_TOKENS];
    assert!(document(br#"{"id":"one","id":"two"}"#, &mut tokens).is_err());
}

#[test]
fn mime_header_words_unicode_folding_and_send_size() {
    parse(br#"{"id":"a","payload":{"headers":[{"name":"Subject","value":"=?UTF-8?Q?Hola_=C3=A1?= \r\n =?UTF-8?B?8J+YgA==?="}]}}"#, |v| {
        assert_eq!(summary(Provider::Gmail, v).unwrap().subject.as_str(), "Hola á😀");
    });
    let subject = "é".repeat(128);
    let body = "a".repeat(BODY_BYTES);
    let mut request = Text::<32768>::default();
    send_body(
        Provider::Gmail,
        "x@example.test",
        &subject,
        &body,
        &mut request,
    )
    .unwrap();
    parse(request.as_str().as_bytes(), |v| {
        let mut mime = vec![0; 32768];
        let n = decode64(
            v.member("raw").unwrap().unwrap().chars().unwrap(),
            &mut mime,
        )
        .unwrap();
        let mime = core::str::from_utf8(&mime[..n]).unwrap();
        let header = mime.split("\r\nMIME-Version").next().unwrap();
        for part in header.split("=?UTF-8?B?").skip(1) {
            let encoded = part.split("?=").next().unwrap();
            assert!(encoded.len() + 12 <= 75);
            let mut bytes = [0; 64];
            let len = decode64(
                encoded.chars().map(|c| match c {
                    '+' => '-',
                    '/' => '_',
                    c => c,
                }),
                &mut bytes,
            )
            .unwrap();
            assert!(core::str::from_utf8(&bytes[..len]).is_ok());
        }
    });
    assert!(send_body(
        Provider::Outlook,
        "x@example.test",
        "title",
        &"a".repeat(BODY_BYTES + 1),
        &mut String::new()
    )
    .is_err());
}

#[test]
fn gmail_multipart_plain_never_fetches_html_or_attachments() {
    parse(br#"{"id":"abc","snippet":"preview","payload":{"mimeType":"multipart/alternative","headers":[{"name":"Subject","value":"Hello"},{"name":"From","value":"sender@example.test"}],"parts":[{"mimeType":"text/html","body":{"data":"PGltZyBzcmM9Imh0dHBzOi8vZXZpbC50ZXN0Ij4"}},{"mimeType":"text/plain","body":{"data":"SGVsbG8g8J-YgAo"}}]}}"#, |v| {
        let m = message(Provider::Gmail, v).unwrap(); assert_eq!(m.summary.subject.as_str(), "Hello"); assert_eq!(m.text.as_str(), "Hello 😀\n");
    });
    parse(
        br#"{"id":"abc","payload":{"mimeType":"text/plain","body":{"attachmentId":"remote"}}}"#,
        |v| {
            assert!(matches!(
                message(Provider::Gmail, v),
                Err(Error::Unsupported)
            ))
        },
    );
    parse(
        br#"{"id":"abc","payload":{"mimeType":"text/html","body":{"data":"PHNjcmlwdD4"}}}"#,
        |v| {
            assert!(matches!(
                message(Provider::Gmail, v),
                Err(Error::Unsupported)
            ))
        },
    );
    parse(br#"{"id":"abc","subject":"hello","bodyPreview":"","body":{"contentType":"html","content":"<script>alert(1)</script>"}}"#, |v| assert!(matches!(message(Provider::Outlook, v), Err(Error::Unsupported))));
}

#[test]
fn base64_and_utf8_reject_malformed_and_oversized_messages() {
    for bad in ["A", "Zh", "a===", "Zg=a", "Zg==x", "!!!!", "Zg="] {
        assert!(decode64(bad.chars(), &mut [0; 32]).is_err(), "{bad}");
    }
    assert_eq!(decode64("aGVsbG8".chars(), &mut [0; 4]), Err(Error::Limit));
    parse(
        br#"{"id":"a","payload":{"mimeType":"text/plain","body":{"data":"_w"}}}"#,
        |v| assert!(matches!(message(Provider::Gmail, v), Err(Error::Encoding))),
    );
    parse(
        br#"{"id":"a","payload":{"mimeType":"text/plain","body":{"data":"G1sySg"}}}"#,
        |v| assert!(matches!(message(Provider::Gmail, v), Err(Error::Encoding))),
    );
    let mut encoded = String::new();
    encode64(&vec![b'a'; BODY_BYTES + 1], &mut encoded).unwrap();
    parse(
        format!(
            r#"{{"id":"a","payload":{{"mimeType":"text/plain","body":{{"data":"{encoded}"}}}}}}"#
        )
        .as_bytes(),
        |v| assert!(matches!(message(Provider::Gmail, v), Err(Error::Limit))),
    );
}

#[test]
fn send_quotes_json_and_prevents_mime_header_injection() {
    for p in [Provider::Gmail, Provider::Outlook] {
        assert_eq!(
            send_body(
                p,
                "x@example.test\r\nBcc: victim@example.test",
                "title",
                "body",
                &mut String::new()
            ),
            Err(Error::Encoding)
        );
        assert_eq!(
            send_body(
                p,
                "x@example.test",
                "title\nBcc: victim",
                "body",
                &mut String::new()
            ),
            Err(Error::Encoding)
        );
    }
    let mut out = String::new();
    send_body(
        Provider::Outlook,
        "x@example.test",
        "a \"quote\"",
        "text\n\\",
        &mut out,
    )
    .unwrap();
    parse(out.as_bytes(), |v| {
        let m = v.member("message").unwrap().unwrap();
        assert!(m
            .member("subject")
            .unwrap()
            .unwrap()
            .string_eq("a \"quote\"")
            .unwrap());
    });
    out.clear();
    send_body(
        Provider::Gmail,
        "x@example.test",
        "Hello",
        "plain\nmessage",
        &mut out,
    )
    .unwrap();
    parse(out.as_bytes(), |v| {
        let raw = v.member("raw").unwrap().unwrap();
        let mut decoded = [0; 4096];
        let n = decode64(raw.chars().unwrap(), &mut decoded).unwrap();
        let mime = core::str::from_utf8(&decoded[..n]).unwrap();
        assert!(mime.starts_with("To: x@example.test\r\nSubject: =?UTF-8?B?SGVsbG8=?="));
        assert!(mime.contains("Content-Transfer-Encoding: base64\r\n\r\ncGxhaW4KbWVzc2FnZQ=="));
    });
}

#[test]
fn missing_public_client_never_creates_connected_state() {
    assert_eq!(
        Config {
            client_id: "",
            tenant: "common"
        }
        .validate(Provider::Gmail),
        Err(Error::MissingConfiguration)
    );
    assert_eq!(
        Config {
            client_id: "client",
            tenant: "../evil"
        }
        .validate(Provider::Outlook),
        Err(Error::Configuration)
    );
    let tokens = oauth::Tokens::default();
    assert!(!tokens.connected(0));
    assert_eq!(tokens.bearer(0), Err(Error::NotConnected));
}

#[test]
fn device_poll_backoff_denial_expiry_cancel() {
    let cfg = Config {
        client_id: "fixture-public-client",
        tenant: "common",
    };
    parse(br#"{"device_code":"fixture-only","user_code":"ABCD","verification_uri":"https://microsoft.com/devicelogin","expires_in":60,"interval":5}"#, |v| {
        let mut d = oauth::Device::parse(v, 100).unwrap();
        assert_eq!(d.poll_body(&cfg, 5099, &mut String::new()), Err(Error::Pending));
        d.poll_body(&cfg, 5100, &mut String::new()).unwrap();
        assert_eq!(d.error(Error::SlowDown, 5100), Err(Error::SlowDown));
        assert_eq!(d.poll_body(&cfg, 10100, &mut String::new()), Err(Error::Pending));
        d.poll_body(&cfg, 15100, &mut String::new()).unwrap();
        assert_eq!(d.error(Error::Denied, 15100), Err(Error::Denied));
        assert_eq!(d.poll_body(&cfg, 25100, &mut String::new()), Err(Error::Cancelled));
        let mut d = oauth::Device::parse(v, 0).unwrap();
        assert_eq!(d.poll_body(&cfg, 60000, &mut String::new()), Err(Error::Expired));
    });
    parse(br#"{"device_code":"fake","user_code":"ABCD","verification_uri":"https://evil.test","expires_in":60}"#, |v| assert!(matches!(oauth::Device::parse(v, 0), Err(Error::Endpoint))));
}

#[test]
fn google_callback_state_pkce_denial_replay_expiry() {
    let cfg = Config {
        client_id: "fixture-public-client",
        tenant: "",
    };
    let entropy = [23; 64];
    let challenge = [42; 32];
    let mut url = String::new();
    let mut flow = oauth::Google::begin(&cfg, &entropy, &challenge, 4321, 0, &mut url).unwrap();
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains("http%3A%2F%2F127.0.0.1%3A4321%2Foauth2%2Fcallback"));
    let state = url
        .split("&state=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    assert_eq!(
        flow.callback_body(
            &cfg,
            "/oauth2/callback?state=wrong&code=fixture",
            1,
            &mut String::new()
        ),
        Err(Error::State)
    );
    assert_eq!(
        flow.callback_body(
            &cfg,
            &format!("/oauth2/callback?state={state}&state={state}&code=fixture"),
            1,
            &mut String::new()
        ),
        Err(Error::State)
    );
    let mut form = String::new();
    flow.callback_body(
        &cfg,
        &format!("/oauth2/callback?state={state}&code=fixture%2Bcode"),
        1,
        &mut form,
    )
    .unwrap();
    assert!(form.contains("code=fixture%2Bcode"));
    assert!(form.contains("code_verifier="));
    assert_eq!(
        flow.callback_body(
            &cfg,
            &format!("/oauth2/callback?state={state}&code=fixture"),
            2,
            &mut String::new()
        ),
        Err(Error::Cancelled)
    );
    let mut flow =
        oauth::Google::begin(&cfg, &entropy, &challenge, 4321, 0, &mut String::new()).unwrap();
    assert_eq!(
        flow.callback_body(
            &cfg,
            &format!("/oauth2/callback?state={state}&error=access_denied"),
            2,
            &mut String::new()
        ),
        Err(Error::Denied)
    );
    let mut flow =
        oauth::Google::begin(&cfg, &entropy, &challenge, 4321, 0, &mut String::new()).unwrap();
    assert_eq!(
        flow.callback_body(
            &cfg,
            &format!("/oauth2/callback?state={state}&code=fixture"),
            600000,
            &mut String::new()
        ),
        Err(Error::Expired)
    );
}

#[test]
fn tokens_expire_refresh_rotate_and_never_accept_partial_scopes() {
    let mut t = oauth::Tokens::default();
    parse(br#"{"token_type":"Bearer","access_token":"fixture-access","refresh_token":"fixture-refresh","expires_in":1,"scope":"Mail.Read Mail.Send"}"#, |v| t.accept(Provider::Outlook, v, 1000, false).unwrap());
    assert!(t.connected(1999));
    assert_eq!(t.bearer(2000), Err(Error::Expired));
    parse(
        br#"{"token_type":"Bearer","access_token":"fixture-next","expires_in":10}"#,
        |v| t.accept(Provider::Outlook, v, 2000, true).unwrap(),
    );
    assert!(t.can_refresh());
    parse(br#"{"token_type":"Bearer","access_token":"fixture-no-read","expires_in":10,"scope":"Mail.Send"}"#, |v| assert_eq!(t.accept(Provider::Outlook, v, 2000, false), Err(Error::Denied)));
    assert_eq!(t.bearer(2000).unwrap(), "fixture-next");
    t.clear();
    assert!(!t.can_refresh());
    assert_eq!(t.bearer(2000), Err(Error::NotConnected));
}

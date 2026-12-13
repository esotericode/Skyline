use super::*;
use crate::{model::Digests, settings::AppSettings};
use std::{cell::RefCell, collections::VecDeque, io::Cursor};
use zip::{ZipWriter, write::SimpleFileOptions};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const TAG: &str = "daily-test";

struct Mock {
    replies: RefCell<VecDeque<Reply>>,
    calls: RefCell<Vec<(String, Option<String>)>>,
}
impl Mock {
    fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: RefCell::new(replies.into()),
            calls: RefCell::default(),
        }
    }
}
impl Client for Mock {
    fn get(&self, url: &str, etag: Option<&str>) -> Result<Reply> {
        self.calls
            .borrow_mut()
            .push((url.to_owned(), etag.map(String::from)));
        Ok(self
            .replies
            .borrow_mut()
            .pop_front()
            .expect("unexpected request"))
    }
}
fn reply(status: u16, data: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status,
        headers: HeaderMap::new(),
        body: Box::new(Cursor::new(data.into())),
    }
}
fn dat(name: &str) -> String {
    format!(
        r#"<datafile><header><name>{name}</name></header><game name="Example"><rom name="Example.gb" size="5" sha1="{SHA}"/></game></datafile>"#
    )
}
fn pack(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = ZipWriter::new(Cursor::new(vec![]));
    for (path, xml) in files {
        out.start_file(*path, SimpleFileOptions::default()).unwrap();
        out.write_all(xml.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}
fn release(bytes: &[u8]) -> Reply {
    let json = serde_json::json!({"tag_name":TAG,"assets":[
        {"name":"filtered.zip","size":1,"browser_download_url":"ignored"},
        {"name":ASSET,"size":bytes.len(),"browser_download_url":format!("{REPO}/releases/download/{TAG}/{ASSET}"),"digest":format!("sha256:{:x}",Sha256::digest(bytes))}
    ]});
    let mut r = reply(200, json.to_string());
    r.headers.insert("etag", "\"etag1\"".parse().unwrap());
    r
}
fn responses(bytes: Vec<u8>) -> Mock {
    Mock::new(vec![release(&bytes), reply(200, bytes)])
}
fn install(store: &mut Store, name: &str) -> DatabaseInfo {
    let client = responses(pack(&[("test.dat", &dat(name))]));
    let info = update(store, &client, &Default::default(), |_| {}).unwrap();
    assert_eq!(client.calls.borrow()[1], (info.url.clone(), None));
    info
}
#[test]
fn unchanged_release_skips_archive_and_reopens_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("test.db");
    let mut store = Store::open(&path).unwrap();
    let info = install(&mut store, "Test");
    assert_eq!((info.catalogs, info.entries), (1, 1));
    let client = Mock::new(vec![
        reply(304, ""),
        release(&pack(&[("test.dat", &dat("Test"))])),
    ]);
    for _ in 0..2 {
        let checked = update(&mut store, &client, &Default::default(), |p| {
            assert!(matches!(p, Progress::Checking))
        })
        .unwrap();
        assert_eq!(info.installed, checked.installed);
    }
    assert_eq!(
        *client.calls.borrow(),
        vec![(LATEST.into(), info.etag.clone()); 2]
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    let summary = store.managed_summary().unwrap();
    assert_eq!(summary.catalogs.len(), 1);
    let p = &summary.catalogs[0].provenance;
    assert!(p.provider.contains("No-Intro") && p.origin.to_string_lossy().contains(&info.url));
    assert_eq!(
        store.snapshot(&p.snapshot_sha256).unwrap(),
        dat("Test").as_bytes()
    );
    let digests = Digests {
        sha1: Some(SHA.to_owned()),
        ..Default::default()
    };
    assert_eq!(
        store.managed_index().unwrap().identify(5, &digests).status,
        Verification::Exact
    );
}
#[test]
fn updates_keep_custom_membership_and_in_progress_scans_isolated() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&tmp.path().join("test.db")).unwrap();
    std::fs::write(tmp.path().join("my.dat"), dat("Custom")).unwrap();
    store
        .sync_catalog_folder(tmp.path(), &Default::default(), |_, _, _| {})
        .unwrap();
    install(&mut store, "Old");
    let old = store.managed_index().unwrap();
    install(&mut store, "New");
    install(&mut store, "Latest");
    let hash = Digests {
        sha1: Some(SHA.into()),
        ..Default::default()
    };
    assert_eq!(old.identify(5, &hash).candidates[0].system, "Old");
    assert_eq!(store.managed_summary().unwrap().catalogs[0].name, "Latest");
    let local = store.reference_summary(Some(tmp.path())).unwrap();
    assert_eq!(local.catalogs.len(), 1);
    assert_eq!(local.catalogs[0].name, "Custom");
    assert_eq!(store.catalogs().unwrap().len(), 2);
}
#[test]
fn corrupt_partial_unsafe_and_cancelled_updates_roll_back() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&tmp.path().join("test.db")).unwrap();
    let previous = install(&mut store, "Keep");
    let good = pack(&[("first.dat", &dat("New"))]);
    let mut wrong = good.clone();
    wrong[0] ^= 1;
    for mock in [
        Mock::new(vec![release(&good), reply(200, wrong)]),
        Mock::new(vec![release(&good), reply(200, &good[..10])]),
        responses(pack(&[("first.dat", &dat("New")), ("bad.dat", "broken")])),
        responses(pack(&[("../outside.dat", &dat("Outside"))])),
        responses(pack(&[(
            "empty.dat",
            "<datafile><header><name>Empty</name></header></datafile>",
        )])),
        responses(vec![0; 512]),
        Mock::new(vec![reply(502, "")]),
    ] {
        assert!(update(&mut store, &mock, &Default::default(), |_| {}).is_err());
        assert_eq!(store.database_info().unwrap().as_ref(), Some(&previous));
        assert_eq!(store.catalogs().unwrap().len(), 1);
        assert_eq!(store.managed_summary().unwrap().catalogs[0].name, "Keep");
    }
    for during_download in [true, false] {
        let cancel = Cancellation::default();
        let result = update(&mut store, &responses(good.clone()), &cancel, |p| {
            if matches!(p,Progress::Download(n,_) if n>0) && during_download
                || matches!(p, Progress::Finishing) && !during_download
            {
                cancel.cancel();
            }
        });
        assert!(result.is_err() && cancel.is_cancelled());
        assert_eq!(store.database_info().unwrap().as_ref(), Some(&previous));
        assert_eq!(store.catalogs().unwrap().len(), 1);
    }
}
#[test]
fn refuses_untrusted_archive_urls_or_missing_digest_before_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&tmp.path().join("test.db")).unwrap();
    for (field, value) in [
        ("browser_download_url", "https://example.org/bad.zip"),
        ("digest", "sha256:bad"),
        ("name", "Fresh1G1R-Hearto-No-Intro.zip"),
    ] {
        let mut metadata: serde_json::Value = json(release(b"test")).unwrap();
        metadata["assets"][1][field] = value.into();
        let client = Mock::new(vec![reply(200, metadata.to_string())]);
        assert!(update(&mut store, &client, &Default::default(), |_| {}).is_err());
        assert_eq!(client.calls.borrow().len(), 1);
    }
}
#[test]
fn rate_limit_is_persisted_per_provider() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("test.db");
    let store = Store::open(&path).unwrap();
    let mut blocked = reply(429, "");
    blocked
        .headers
        .insert("retry-after", "600".parse().unwrap());
    let client = Mock::new(vec![blocked]);
    assert!(lookup_with(&store, &client, SHA, &Default::default()).is_err());
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(lookup_with(&store, &client, SHA, &Default::default()).is_err());
    assert_eq!(store.provider_pause(GITHUB).unwrap(), 0);
    assert!(store.provider_pause(HASHEOUS).unwrap() >= now() + 590);
    assert_eq!(client.calls.borrow().len(), 1);
    let mut headers = HeaderMap::new();
    headers.insert(
        "retry-after",
        "Thu, 01 Jan 1970 00:03:00 GMT".parse().unwrap(),
    );
    assert_eq!(retry_time(&headers, 100), 180);
    headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
    headers.insert("x-ratelimit-reset", "256".parse().unwrap());
    assert_eq!(retry_time(&headers, 100), 256);
}
#[test]
fn hasheous_sends_only_a_selected_unknown_digest_and_never_verifies_it() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("test.db")).unwrap();
    let mut record = crate::scan::issue(
        "private path.zip".into(),
        Verification::Unknown,
        "Example".into(),
    );
    record.member = Some("private name.gba".into());
    record.digests = Some(Digests {
        sha1: Some(SHA.into()),
        ..Default::default()
    });
    let result = serde_json::json!({"name":"Example","platform":{"name":"GBA"},"signature":{"rom":{"sha1":SHA,"signatureSource":"No-Intro"}}});
    let client = Mock::new(vec![
        reply(200, result.to_string()),
        reply(404, ""),
        reply(200, result.to_string().replace(SHA, &"f".repeat(40))),
    ]);
    let cancel = Cancellation::default();
    assert!(lookup_with(&store, &client, "../bad", &cancel).is_err());
    let suggestion = lookup_with(&store, &client, unknown_sha1(&record).unwrap(), &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(suggestion.title, "Example");
    assert_eq!(suggestion.system.as_deref(), Some("GBA"));
    assert_eq!(suggestion.source.as_deref(), Some("No-Intro"));
    assert_eq!(client.calls.borrow()[0], (format!("{LOOKUP}{SHA}"), None));
    assert_eq!(record.result.status, Verification::Unknown);
    assert!(
        lookup_with(&store, &client, SHA, &cancel)
            .unwrap()
            .is_none()
    );
    assert!(lookup_with(&store, &client, SHA, &cancel).is_err());
    record.result.status = Verification::Exact;
    assert!(unknown_sha1(&record).is_none());
}
#[test]
fn old_preferences_leave_network_options_off() {
    let settings: AppSettings = serde_json::from_str(
        r#"{"revision":2,"dat_folder":"Local","weekly_updates":true,"online_lookup":true}"#,
    )
    .unwrap();
    let settings = settings.migrate();
    assert!(!settings.managed && !settings.weekly_updates && !settings.online_lookup);
    assert_eq!(settings.dat_folder, "Local");
}

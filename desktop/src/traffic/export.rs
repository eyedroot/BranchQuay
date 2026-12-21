use super::{filter_at, items, string};
use crate::State;
use rune::{FileDialogOptions, Tx};
use serde_json::{Value, json};
use std::path::Path;

fn summaries(s: &State) -> Vec<Value> {
    let needle = s.traffic.search.text.trim().to_lowercase();
    items(&s.snapshot, "events")
        .iter()
        .filter(|event| {
            s.traffic.matches(
                event,
                &s.snapshot,
                s.services.data(),
                filter_at(s.layout.filter),
                &needle,
            )
        })
        .map(|event| {
            let mut row = json!({});
            for key in [
                "id",
                "kind",
                "at",
                "from",
                "to",
                "method",
                "path",
                "status",
                "protocol",
                "port",
                "duration_ms",
                "request_bytes",
                "response_bytes",
                "complete",
            ] {
                if let Some(value) = event.get(key) {
                    row[key] = value.clone();
                }
            }
            row
        })
        .collect()
}

pub(crate) fn choose(s: &mut State, tx: &mut Tx) {
    if s.busy {
        return;
    }
    let records = summaries(s);
    if records.is_empty() {
        s.error(
            s.tr(
                "No matching records to export.",
                "내보낼 기록이 없습니다.",
                "書き出せる履歴がありません。",
            )
            .into(),
        );
        return;
    }
    let epoch = s.snapshot["history_epoch"].as_u64();
    let title = s.tr(
        "Export filtered history",
        "필터링한 기록 내보내기",
        "絞り込んだ履歴を書き出す",
    );
    let message = s.tr(
        "Includes paths, which may be private. Excludes query strings, headers and bodies.",
        "경로에 민감한 정보가 있을 수 있습니다. 쿼리, 헤더, 본문은 제외합니다.",
        "パスに個人情報が含まれる場合があります。クエリ、ヘッダー、本文は除外します。",
    );
    tx.save_file(
        FileDialogOptions {
            title: title.into(),
            file_name: Some("branchquay-traffic.json".into()),
            filters: vec![("JSON".into(), vec!["json".into()])],
            message: Some(message.into()),
            ..Default::default()
        },
        move |s: &mut State, result, tx| {
            match result {
                Ok(Some(path)) if s.snapshot["history_epoch"].as_u64() == epoch => {
                    s.request("export-traffic", json!({"path":path,"records":records}));
                }
                Err(e) => s.error(e.to_string()),
                _ => {}
            }
            tx.instant();
        },
    );
}

pub(crate) fn write(input: &Value) -> Result<Value, String> {
    let path = Path::new(string(input, "path"));
    let dir = path.parent().ok_or("No destination folder")?;
    let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&file, &input["records"]).map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_uses_visible_filter_without_headers_cookies_or_bodies() {
        let mut s = State::default();
        s.layout.filter = 4;
        s.snapshot = json!({"events":[
            {"id":2,"path":"/orders","status":500,"request_headers":[["x","private"]],"query":"private","request_body":"private","response_body":"private"},
            {"id":1,"path":"/ok","status":200}
        ]});
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("export.json");
        write(&json!({"path":dest,"records":summaries(&s)})).unwrap();
        let report: Value = serde_json::from_slice(&std::fs::read(dest).unwrap()).unwrap();
        assert_eq!(report, json!([{"id":2,"path":"/orders","status":500}]));
    }
}

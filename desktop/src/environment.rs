use crate::{Page, State, design::*};
use rune::{El, Key, KeyEvent, ScrollSpec, Span, TextEdit, Tx, col, spacer, text_input};
use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs::File,
    io::{Read, Write},
    os::fd::OwnedFd,
    path::{Component, Path},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

mod syntax;

struct HighlightCache {
    revision: u64,
    colors: [rune::Color; 4],
    spans: Rc<[Span]>,
}

const LIMIT: usize = 1024 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub(crate) struct Environment {
    id: String,
    file: String,
    original: Option<String>,
    content: TextEdit,
    highlights: RefCell<Option<HighlightCache>>,
    search: TextEdit,
    shown: bool,
    confirm: bool,
    exit_pending: bool,
    pending_file: Option<String>,
}
impl Environment {
    pub fn visible(&self, s: &State) -> bool {
        self.shown && s.active() && !self.file.is_empty()
    }
    pub fn defer_exit(&mut self) -> bool {
        if !self.dirty() {
            return false;
        }
        self.pending_file = None;
        self.confirm = true;
        self.exit_pending = true;
        true
    }
    pub fn receive(&mut self, op: &str, mut value: Value) {
        if matches!(op, "env/open" | "env/read" | "env/save") {
            self.file = value["file"].as_str().unwrap_or_default().to_owned();
            self.original = match value["content"].take() {
                Value::String(text) => Some(text),
                _ => None,
            };
            if op != "env/save" {
                self.content = TextEdit::new(self.original.as_deref().unwrap_or(""));
                self.content.set_caret(0);
                self.search = TextEdit::default();
                self.highlights.get_mut().take();
            }
            self.confirm = false;
            self.exit_pending = false;
            self.pending_file = None;
        }
    }
    fn colors(&self, p: Palette) -> Rc<[Span]> {
        let revision = self.content.content_revision();
        let colors = [p.accent, p.green, p.orange, p.muted];
        let mut cache = self.highlights.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.revision == revision
            && entry.colors == colors
        {
            return entry.spans.clone();
        }
        let spans = Rc::from(syntax::spans(&self.content.text, p));
        *cache = Some(HighlightCache {
            revision,
            colors,
            spans: Rc::clone(&spans),
        });
        spans
    }
    pub fn conceal(&mut self) {
        self.shown = false;
        self.search = TextEdit::default();
    }
    fn find(&mut self, previous: bool) -> bool {
        let needle = self.search.text.as_str();
        if !self.shown || needle.is_empty() {
            return false;
        }
        let (start, end) = self.content.range();
        let text = &self.content.text;
        let position = if previous {
            text[..start].rfind(needle).or_else(|| text.rfind(needle))
        } else {
            text[end..]
                .find(needle)
                .map(|at| end + at)
                .or_else(|| text.find(needle))
        };
        let Some(position) = position else {
            return false;
        };
        self.content
            .set_selection(position, position + needle.len());
        true
    }
    pub fn dirty(&self) -> bool {
        self.content.text != self.original.as_deref().unwrap_or("")
    }
}
fn content(s: &mut State) -> &mut TextEdit {
    &mut s.env.content
}
fn search(s: &mut State) -> &mut TextEdit {
    &mut s.env.search
}
fn close(s: &mut State) {
    s.env.exit_pending = false;
    if s.env.dirty() {
        s.env.pending_file = None;
        s.env.confirm = true;
    } else {
        s.navigate(Page::Traffic);
    }
}
fn select(s: &mut State, file: &str) {
    if s.busy || s.env.file == file {
        return;
    }
    if s.env.dirty() {
        s.env.exit_pending = false;
        s.env.pending_file = Some(file.into());
        s.env.confirm = true;
    } else {
        s.request("env/read", json!({"id":s.env.id,"file":file}));
    }
}
fn save(s: &mut State) {
    if !s.busy && s.env.shown && s.env.file != ".env.example" && s.env.dirty() {
        s.request("env/save", json!({"id":s.env.id,"file":s.env.file,"original":s.env.original,"content":s.env.content.text}));
    }
}
pub(crate) fn open(s: &mut State, id: &str) {
    s.navigate(Page::Environment);
    s.env = Environment::default();
    s.env.id = id.into();
    s.env.shown = s.active();
    s.request("env/open", json!({"id":id,"file":".env"}));
}
pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Command('s') => save(s),
        Key::Command('g') => {
            if s.env.find(ev.mods.shift) {
                tx.focus("env-content", false);
            }
        }
        Key::Enter if tx.focused() == Some("env-search") => {
            if s.env.find(ev.mods.shift) {
                tx.focus("env-content", false);
            }
        }
        Key::Command('q') if s.env.dirty() => {
            s.env.defer_exit();
        }
        Key::Command('w') => close(s),
        Key::Command('f') => {
            tx.focus("env-search", true);
        }
        Key::Escape => {
            if s.env.confirm {
                s.env.exit_pending = false;
                s.env.confirm = false;
            } else {
                close(s);
            }
        }
        _ => return false,
    }
    s.finish_action(tx);
    true
}
pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32) -> El {
    let e = &s.env;
    let mut files = control_row().gap(6.);
    for file in [".env", ".env.local", ".env.example"] {
        files = files.child(choice(
            format!("env-{file}"),
            file,
            e.file == file,
            p,
            move |s| select(s, file),
        ));
    }
    let mut title = s.tr("Environment", "환경 변수", "環境変数").to_owned();
    let mut location = String::new();
    if let Some(site) = crate::projects::lookup(s, &e.id) {
        title.push_str(" · ");
        title.push_str(crate::projects::display_name(site));
        if let Some(branch) = site["branch"].as_str().filter(|name| !name.is_empty()) {
            title.push_str(" / ");
            title.push_str(branch);
        }
        location = crate::projects::string(site, "path").to_owned();
    }
    let mut body = col()
        .gap(12.)
        .padding(20.)
        .w(width)
        .h(height)
        .fill(p.card)
        .radius(12.)
        .child(
            control_row()
                .gap(9.)
                .child(bold(&title, 17., p.ink).min_w(0.).grow(1.).help(title))
                .child(button(
                    "env-close",
                    s.tr("Close", "닫기", "閉じる"),
                    p,
                    close,
                )),
        )
        .child(
            label(&location, 12., p.muted)
                .key("env-location")
                .help(location)
                .selectable(true),
        )
        .child(files.key("env-files").child(spacer()).child(button(
            "env-show",
            if e.shown {
                s.tr("Hide", "숨기기", "隠す")
            } else {
                s.tr("Show", "보기", "表示")
            },
            p,
            |s| {
                if s.active() && !s.busy && !s.env.file.is_empty() {
                    if s.env.shown {
                        s.env.conceal();
                    } else {
                        s.env.shown = true;
                        s.next_focus = Some("env-content");
                    }
                }
            },
        )));
    if e.file.is_empty() {
        return body.child(label(
            if s.busy {
                s.tr("Loading…", "불러오는 중…", "読み込み中…")
            } else {
                s.tr(
                    "Choose a file to open.",
                    "열 파일을 선택하세요.",
                    "ファイルを選択してください。",
                )
            },
            13.,
            p.muted,
        ));
    }
    if e.visible(s) {
        let count = if e.search.text.is_empty() {
            0
        } else {
            e.content.text.matches(&e.search.text).count()
        };
        body = body.child(
            control_row()
                .gap(8.)
                .child(
                    field(
                        "env-search",
                        &e.search,
                        s.tr("Find", "찾기", "検索"),
                        p,
                        search,
                    )
                    .grow(1.)
                    .min_w(0.),
                )
                .child(tool(
                    "env-previous",
                    "back",
                    s.tr("Previous match", "이전 일치 항목", "前の一致"),
                    p,
                    |s| {
                        if s.env.find(true) {
                            s.next_focus = Some("env-content");
                        }
                    },
                ))
                .child(tool(
                    "env-next",
                    "chevron",
                    s.tr("Next match", "다음 일치 항목", "次の一致"),
                    p,
                    |s| {
                        if s.env.find(false) {
                            s.next_focus = Some("env-content");
                        }
                    },
                ))
                .child(
                    label(
                        format!("{}  {count}", s.tr("Matches", "일치 항목", "一致")),
                        12.,
                        p.muted,
                    )
                    .key("env-matches"),
                ),
        );
        let field = text_input(
            &e.content,
            code_style(s.layout.font_size as f32).lh(s.layout.font_size as f32 * 1.55),
        )
        .key("env-content")
        .label(format!(
            "{} {}",
            s.tr("Environment file", "환경 변수 파일", "環境変数ファイル"),
            e.file
        ))
        .return_inserts_newline(true)
        .reveal_caret_on_focus(true)
        .read_only(e.file == ".env.example" || s.busy || e.confirm)
        .w_full()
        .min_w(0.)
        .min_h((height - 244.).max(80.))
        .padding(12.)
        .wrap_anywhere()
        .color(p.ink)
        .spans_shared(e.colors(p))
        .on_edit(content);
        body = body.child(
            col()
                .key("env-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .fill(p.bg)
                .border(1., p.line)
                .radius(8.)
                .clip_soft(8.)
                .child(field),
        );
        let status = if e.file == ".env.example" {
            s.tr("Read-only template", "읽기 전용 예제", "読み取り専用の例")
        } else if e.original.is_none() {
            s.tr("New file", "새 파일", "新規ファイル")
        } else if e.dirty() {
            s.tr("Unsaved changes", "저장하지 않은 변경", "未保存の変更")
        } else {
            s.tr("Saved", "저장됨", "保存済み")
        };
        if !e.confirm {
            let mut footer = control_row()
                .key("env-status")
                .h(CONTROL_HEIGHT)
                .gap(10.)
                .child(label(
                    status,
                    12.,
                    if e.dirty() { p.orange } else { p.muted },
                ))
                .child(spacer());
            if e.file != ".env.example" {
                let enabled = e.dirty() && !s.busy;
                let title = s.tr("Save  ⌘S", "저장  ⌘S", "保存  ⌘S");
                footer = footer.child(if enabled {
                    control_row()
                        .key("env-save-row")
                        .child(primary("env-save", title, p, save))
                } else {
                    button(
                        "env-save-disabled",
                        title,
                        Palette { ink: p.muted, ..p },
                        save,
                    )
                    .disabled(true)
                });
            }
            body = body.child(footer);
        }
    } else {
        body = body.child(col().key("env-hidden").grow(1.).child(label(
            s.tr(
                "Values are hidden. Select Show to edit.",
                "값이 숨겨져 있습니다. 편집하려면 보기를 선택하세요.",
                "値は非表示です。編集するには表示を選択してください。",
            ),
            13.,
            p.muted,
        )));
    }
    if e.confirm {
        body = body.child(
            control_row()
                .key("env-confirm")
                .gap(8.)
                .child(label(
                    s.tr(
                        "Discard unsaved changes?",
                        "저장하지 않은 변경을 버릴까요?",
                        "未保存の変更を破棄しますか？",
                    ),
                    13.,
                    p.ink,
                ))
                .child(button(
                    "env-cancel",
                    s.tr("Cancel", "취소", "キャンセル"),
                    p,
                    |s| {
                        s.env.exit_pending = false;
                        s.env.confirm = false;
                    },
                ))
                .child(danger(
                    "env-discard",
                    s.tr("Discard", "버리기", "破棄"),
                    p,
                    |s| {
                        s.env.confirm = false;
                        if s.env.exit_pending {
                            s.env = Default::default();
                            s.quit_confirmed = true;
                        } else if let Some(file) = s.env.pending_file.take() {
                            s.request("env/read", json!({"id":s.env.id,"file":file}));
                        } else {
                            s.navigate(Page::Traffic);
                        }
                    },
                )),
        );
    }
    body
}

fn directory(path: &Path) -> Result<OwnedFd, String> {
    if !path.is_absolute() {
        return Err("Project path is not absolute".into());
    }
    let mut dir = fs::open(
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| e.to_string())?;
    for part in path.components() {
        match part {
            Component::RootDir => {}
            Component::Normal(name) => {
                dir = fs::openat(
                    &dir,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| "Cannot open project directory safely".to_string())?
            }
            _ => return Err("Invalid project path".into()),
        }
    }
    Ok(dir)
}
fn read(dir: &OwnedFd, name: &str) -> Result<Option<String>, String> {
    let fd = match fs::openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(_) => return Err("Cannot open environment file safely".into()),
    };
    let stat = fs::fstat(&fd).map_err(|e| e.to_string())?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
        || stat.st_size < 0
        || stat.st_size as u64 > LIMIT as u64
    {
        return Err("Environment file must be a regular file within the size limit".into());
    }
    let mut bytes = Vec::new();
    File::from(fd)
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read environment file".to_string())?;
    if bytes.len() > LIMIT {
        return Err("Environment file exceeds size limit".into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| "Environment file is not UTF-8".into())
}
fn write(dir: &OwnedFd, name: &str, original: Option<&str>, content: &str) -> Result<(), String> {
    if content.len() > LIMIT {
        return Err("Environment file exceeds size limit".into());
    }
    if read(dir, name)?.as_deref() != original {
        return Err("The file changed on disk. Reload it before saving.".into());
    }
    if original == Some(content) {
        return Ok(());
    }
    let temp = format!(
        ".branchquay-env-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let fd = fs::openat(
        dir,
        temp.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )
    .map_err(|_| "Cannot create temporary file".to_string())?;
    let result = (|| {
        let mut file = File::from(fd);
        file.write_all(content.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| "Cannot write temporary file".to_string())?;
        if read(dir, name)?.as_deref() != original {
            return Err("Environment file changed on disk; reload before saving".into());
        }
        if original.is_some() {
            fs::renameat(dir, temp.as_str(), dir, name)
                .map_err(|_| "Cannot replace environment file".to_string())?;
        } else {
            fs::linkat(dir, temp.as_str(), dir, name, AtFlags::empty())
                .map_err(|_| "Cannot create environment file; it may already exist".to_string())?;
        }
        Ok(())
    })();
    let _ = fs::unlinkat(dir, temp.as_str(), AtFlags::empty());
    result
}
pub(crate) fn operation(
    engine: &branchquay::Desktop,
    op: &str,
    input: Value,
) -> Result<Value, String> {
    let id = input["id"].as_str().ok_or("Missing project")?;
    let file = input["file"].as_str().ok_or("Missing filename")?;
    if ![".env.local", ".env", ".env.example"].contains(&file) {
        return Err("Invalid filename".into());
    }
    let overview = engine.overview();
    let project = overview["projects"]
        .as_array()
        .and_then(|ps| ps.iter().find(|p| p["id"] == id && p["trusted"] == true))
        .ok_or("Trusted project not found")?;
    let path = project["path"].as_str().ok_or("Missing project path")?;
    let dir = directory(Path::new(path))?;
    match op {
        "env/open" => match read(&dir, ".env")? {
            Some(content) => Ok(json!({"file":".env","content":content})),
            None => Ok(json!({"file":".env.local","content":read(&dir,".env.local")?})),
        },
        "env/read" => Ok(json!({"file":file,"content":read(&dir, file)?})),
        "env/save" if file != ".env.example" => {
            let original = match &input["original"] {
                Value::Null => None,
                Value::String(s) => Some(s.as_str()),
                _ => return Err("Invalid original content".into()),
            };
            let content = input["content"].as_str().ok_or("Missing content")?;
            write(&dir, file, original, content)?;
            Ok(json!({"file":file,"content":content}))
        }
        _ => Err("Invalid environment operation".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_cycles_over_matches_without_splitting_multibyte_characters() {
        let mut env = Environment {
            content: TextEdit::new("NAME=서울\nCITY=서울\n"),
            search: TextEdit::new("서울"),
            shown: true,
            ..Default::default()
        };
        env.content.set_caret(0);
        assert!(env.find(false));
        assert_eq!(env.content.selected(), "서울");
        let first = env.content.focus;
        assert!(env.find(false));
        assert!(env.content.focus > first);
        assert!(env.find(true));
        assert_eq!(env.content.focus, first);
        env.conceal();
        assert!(!env.find(false));
    }
    #[test]
    fn reads_saves_and_rejects_conflicts_and_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let canonical = temp.path().canonicalize().unwrap();
        let dir = directory(&canonical).unwrap();
        assert_eq!(read(&dir, ".env").unwrap(), None);
        write(&dir, ".env", None, "TEST=one\n").unwrap();
        assert_eq!(read(&dir, ".env").unwrap().as_deref(), Some("TEST=one\n"));
        assert!(write(&dir, ".env", None, "TEST=two\n").is_err());
        write(&dir, ".env", Some("TEST=one\n"), "TEST=two\n").unwrap();
        assert!(write(&dir, ".env", Some("TEST=one\n"), "TEST=three\n").is_err());
        std::os::unix::fs::symlink(".env", canonical.join(".env.local")).unwrap();
        assert!(read(&dir, ".env.local").is_err());
    }
    #[test]
    fn refuses_directory_and_oversized_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let dir = directory(&root).unwrap();
        std::fs::create_dir(root.join(".env")).unwrap();
        assert!(read(&dir, ".env").is_err());
        std::fs::write(root.join(".env.local"), vec![b'x'; LIMIT + 1]).unwrap();
        assert!(read(&dir, ".env.local").is_err());
    }
}

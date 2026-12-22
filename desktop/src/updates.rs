use crate::{Page, State, projects, release::Release, update_resume};
use rune::AppHandle;
use std::{
    cell::Cell,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};

const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Checking,
    Current,
    Available,
    Downloading(u8),
    Ready,
    Installing,
    Failed,
    Unavailable,
}

#[derive(Default)]
pub(crate) struct Updater {
    pub open: bool,
    pub phase: Phase,
    pub version: String,
    pub notes: String,
    pub error: String,
    commands: Option<Sender<Command>>,
    deferred: String,
    restart_after_download: bool,
    pub handed_off: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Check { automatic: bool },
    Download,
    Apply { version: String },
}

fn unavailable(s: &mut State) {
    s.updater.phase = Phase::Unavailable;
    s.updater.error = s.tr(
        "Updates require a signed BranchQuay release for Apple silicon and must be allowed by your Mac.",
        "업데이트하려면 Apple Silicon용 공식 배포판과 Mac의 업데이트 권한이 필요합니다.",
        "更新には Apple シリコン用の公式リリースと Mac の更新権限が必要です。",
    ).into();
}

fn send(s: &mut State, command: Command, phase: Phase) {
    if s.updater
        .commands
        .as_ref()
        .is_some_and(|tx| tx.send(command).is_ok())
    {
        s.updater.phase = phase;
        s.updater.error.clear();
    } else {
        unavailable(s);
    }
}

fn fail(s: &mut State, error: String) {
    s.updater.phase = Phase::Failed;
    s.updater.error = error;
}

fn can_restart(s: &State) -> bool {
    !s.busy
        && !s.env.dirty()
        && !s.pick
        && !s.services.starting()
        && !projects::sites(s)
            .iter()
            .any(|p| p["starting"] == true || p["stopping"] == true)
}

fn apply(s: &mut State) {
    if !can_restart(s) {
        s.updater.error = s
            .tr(
                "Save your changes and wait for running operations to finish.",
                "편집 중인 내용을 저장하고 진행 중인 작업이 끝난 뒤 다시 시도해 주세요.",
                "変更を保存し、進行中の処理が終わってから再試行してください。",
            )
            .into();
        return;
    }
    send(
        s,
        Command::Apply {
            version: s.updater.version.clone(),
        },
        Phase::Installing,
    );
}

pub(crate) fn show(s: &mut State) {
    s.updater.open = true;
}

pub(crate) fn check(s: &mut State) {
    show(s);
    if matches!(
        s.updater.phase,
        Phase::Idle | Phase::Current | Phase::Failed
    ) {
        s.updater.version.clear();
        s.updater.notes.clear();
        send(s, Command::Check { automatic: false }, Phase::Checking);
    }
}

pub(crate) fn later(s: &mut State) {
    if s.updater.phase != Phase::Installing {
        s.updater.restart_after_download = false;
        s.updater.deferred.clone_from(&s.updater.version);
        s.updater.open = false;
    }
}

pub(crate) fn install(s: &mut State) {
    match s.updater.phase {
        Phase::Available => {
            s.updater.restart_after_download = true;
            send(s, Command::Download, Phase::Downloading(0));
        }
        Phase::Ready => apply(s),
        Phase::Failed => check(s),
        _ => {}
    }
}

fn downloaded(s: &mut State, result: Result<(), String>) {
    let restart = std::mem::take(&mut s.updater.restart_after_download);
    match result {
        Ok(()) => {
            s.updater.phase = Phase::Ready;
            if restart && s.updater.open {
                apply(s);
            }
        }
        Err(error) => fail(s, error),
    }
}

fn checked(s: &mut State, result: Result<Option<(String, String)>, String>, automatic: bool) {
    match result {
        Ok(Some((version, notes))) => {
            s.updater.open |= automatic
                && s.active()
                && s.page == Page::Traffic
                && !s.busy
                && !s.pick
                && s.warning.is_none()
                && s.updater.deferred != version;
            s.updater.version = version;
            s.updater.notes = notes;
            s.updater.phase = Phase::Available;
            s.updater.error.clear();
        }
        Ok(None) => {
            s.updater.version.clear();
            s.updater.notes.clear();
            s.updater.phase = Phase::Current;
            s.updater.error.clear();
        }
        Err(error) => fail(s, error),
    }
}

fn run(app: AppHandle<State>, engine: branchquay::Desktop, commands: Receiver<Command>) {
    let Some(release) = Release::new() else {
        app.update(|s, tx| {
            unavailable(s);
            tx.instant();
        });
        return;
    };
    let mut delay = FIRST_CHECK;
    if let Some(error) = release.previous_error() {
        delay = CHECK_INTERVAL;
        app.update(move |s, tx| {
            fail(s, error);
            show(s);
            tx.instant();
        });
    }
    loop {
        let command = commands.recv_timeout(delay);
        delay = CHECK_INTERVAL;
        match command {
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                app.update(|s, tx| {
                    if !s.updater.open
                        && matches!(
                            s.updater.phase,
                            Phase::Idle | Phase::Current | Phase::Available | Phase::Failed
                        )
                    {
                        send(s, Command::Check { automatic: true }, Phase::Checking);
                        tx.instant();
                    }
                });
            }
            Ok(Command::Check { automatic }) => {
                let result = release.check();
                app.update(move |s, tx| {
                    checked(s, result, automatic);
                    tx.instant();
                });
            }
            Ok(Command::Download) => {
                let last = Cell::new(0);
                let result = release.download(&|step, done, total| {
                    let percent = if step.downloads() {
                        (done.saturating_mul(100) / total.max(1)).min(99) as u8
                    } else {
                        100
                    };
                    if percent > last.get() {
                        last.set(percent);
                        app.update(move |s, tx| {
                            if matches!(s.updater.phase, Phase::Downloading(_)) {
                                s.updater.phase = Phase::Downloading(percent);
                                tx.instant();
                            }
                        });
                    }
                });
                app.update(move |s, tx| {
                    downloaded(s, result);
                    tx.instant();
                });
            }
            Ok(Command::Apply { version }) => {
                // The UI snapshot may be paused or stale when another client changes a site.
                let result = update_resume::save(&engine.overview(), &version)
                    .and_then(|()| release.install());
                if result.is_err() {
                    update_resume::clear();
                }
                app.update(move |s, tx| match result {
                    Ok(()) => {
                        s.updater.handed_off = true;
                        tx.quit();
                    }
                    Err(error) => {
                        fail(s, error);
                        tx.instant();
                    }
                });
            }
        }
    }
}

pub(crate) fn start(app: AppHandle<State>, engine: branchquay::Desktop) -> Updater {
    let (sender, commands) = mpsc::channel();
    std::thread::spawn(move || run(app, engine, commands));
    Updater {
        commands: Some(sender),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (State, Receiver<Command>) {
        let (sender, commands) = mpsc::channel();
        let mut s = State::default();
        s.updater.commands = Some(sender);
        (s, commands)
    }

    fn offer(version: &str) -> Result<Option<(String, String)>, String> {
        Ok(Some((version.into(), "Release notes".into())))
    }

    #[test]
    fn background_offer_is_deferred_until_another_version_without_downloading() {
        let (mut s, commands) = state();
        checked(&mut s, offer("1.0.1"), true);
        assert!(s.updater.open);
        later(&mut s);
        checked(&mut s, offer("1.0.1"), true);
        assert!(!s.updater.open);
        checked(&mut s, offer("1.0.2"), true);
        assert!(s.updater.open);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn manual_check_does_not_reopen_a_closed_dialog_or_interrupt_an_editor() {
        let (mut s, commands) = state();
        check(&mut s);
        check(&mut s);
        assert_eq!(
            commands.try_recv().unwrap(),
            Command::Check { automatic: false }
        );
        assert!(commands.try_recv().is_err());
        later(&mut s);
        checked(&mut s, offer("1.0.2"), false);
        assert!(!s.updater.open);
        s.page = Page::Environment;
        checked(&mut s, offer("1.0.3"), true);
        assert!(!s.updater.open);
    }

    #[test]
    fn later_during_download_requires_new_restart_consent() {
        let (mut s, commands) = state();
        checked(&mut s, offer("1.0.1"), true);
        install(&mut s);
        install(&mut s);
        assert_eq!(commands.try_recv().unwrap(), Command::Download);
        later(&mut s);
        show(&mut s);
        downloaded(&mut s, Ok(()));
        assert_eq!(s.updater.phase, Phase::Ready);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn busy_projects_and_failed_downloads_do_not_restart() {
        let (mut s, commands) = state();
        checked(&mut s, offer("1.0.1"), true);
        install(&mut s);
        assert_eq!(commands.try_recv().unwrap(), Command::Download);
        s.snapshot = serde_json::json!({"projects":[{"starting":true}]});
        downloaded(&mut s, Ok(()));
        assert_eq!(s.updater.phase, Phase::Ready);
        assert!(!s.updater.error.is_empty());
        downloaded(&mut s, Err("bad archive".into()));
        assert_eq!(s.updater.phase, Phase::Failed);
        assert!(commands.try_recv().is_err());
        install(&mut s);
        assert_eq!(
            commands.try_recv().unwrap(),
            Command::Check { automatic: false }
        );
    }
}

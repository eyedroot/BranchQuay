use crate::{State, design::*};
use rune::{El, Tx, col, el, row};
use std::collections::{HashSet, VecDeque};
use std::time::Instant;

const HISTORY_LIMIT: usize = 1200;

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    cpu: f32,
    rss_kb: u64,
}

#[derive(Default)]
pub(crate) struct Usage {
    history: VecDeque<(Instant, Sample)>,
    range: usize,
}

impl Usage {
    pub fn push(&mut self, sample: Sample) {
        if self.history.len() == HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.history.push_back((Instant::now(), sample));
    }
}

fn aggregate(output: &str, root: u32) -> Option<Sample> {
    let rows: Vec<(u32, u32, f32, u64)> = output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let row = (
                fields.next()?.parse().ok()?,
                fields.next()?.parse().ok()?,
                fields.next()?.parse::<f32>().ok()?,
                fields.next()?.parse().ok()?,
            );
            if fields.next().is_some() || !row.2.is_finite() || row.2 < 0.0 {
                return None;
            }
            Some(row)
        })
        .collect();
    if !rows.iter().any(|r| r.0 == root) {
        return None;
    }
    let mut included = HashSet::from([root]);
    loop {
        let before = included.len();
        for &(pid, ppid, _, _) in &rows {
            if included.contains(&ppid) {
                included.insert(pid);
            }
        }
        if included.len() == before {
            break;
        }
    }
    let mut result = Sample { cpu: 0., rss_kb: 0 };
    for (pid, _, cpu, rss) in rows {
        if included.contains(&pid) {
            result.cpu += cpu;
            result.rss_kb = result.rss_kb.saturating_add(rss);
        }
    }
    Some(result)
}

pub(crate) fn sample() -> Option<Sample> {
    let output = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,ppid=,%cpu=,rss="])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    aggregate(
        std::str::from_utf8(&output.stdout).ok()?,
        std::process::id(),
    )
}

fn memory(kb: u64) -> String {
    if kb >= 1024 * 1024 {
        format!("{:.1} GB", kb as f64 / 1048576.)
    } else {
        format!("{:.0} MB", kb as f64 / 1024.)
    }
}

fn chart(usage: &Usage, cpu: bool, width: f32, height: f32, p: Palette) -> El {
    let seconds = [300, 1800, 3600][usage.range.min(2)];
    let shown = (width / 2.).floor().max(1.) as usize;
    let mut buckets = vec![None::<f32>; shown];
    for (at, sample) in &usage.history {
        let age = at.elapsed().as_secs_f64();
        if age > seconds as f64 {
            continue;
        }
        let index = ((1. - age / seconds as f64) * shown as f64) as usize;
        let value = if cpu {
            sample.cpu
        } else {
            sample.rss_kb as f32
        };
        buckets[index.min(shown - 1)] = Some(value);
    }
    let max = buckets
        .iter()
        .flatten()
        .copied()
        .fold(if cpu { 100. } else { 1. }, f32::max);
    let bar_width = (width / shown as f32 - 1.).max(1.);
    let mut bars = row().size(width, height).gap(1.).center_y();
    for value in buckets {
        bars = bars.child(
            el().w(bar_width)
                .h(value.map_or(1., |v| (v / max * height).clamp(1., height)))
                .radius(1.)
                .fill(if value.is_none() {
                    rune::Color::TRANSPARENT
                } else if cpu {
                    p.accent
                } else {
                    p.green
                }),
        );
    }
    bars
}

pub(crate) fn header(s: &State, p: Palette, compact: bool) -> El {
    let last = s.usage.history.back().map(|(_, sample)| sample);
    let cpu = last
        .map(|v| format!("{:.0}%", v.cpu))
        .unwrap_or_else(|| "—".into());
    let mem = last.map(|v| memory(v.rss_kb)).unwrap_or_else(|| "—".into());
    let mut content = row()
        .gap(5.)
        .center_y()
        .child(label(format!("CPU {cpu}"), 10., p.muted));
    if !compact {
        content = content.child(chart(&s.usage, true, 25., 16., p));
    }
    content = content.child(label(
        format!("{} {mem}", s.tr("Mem", "메모리", "メモリ")),
        10.,
        p.muted,
    ));
    if !compact {
        content = content.child(chart(&s.usage, false, 25., 16., p));
    }
    row()
        .key("open-usage")
        .role("button")
        .focusable(true)
        .label("Resource usage")
        .radius(6.)
        .px(5.)
        .hover(p.hover)
        .child(content)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.navigate(crate::Page::Usage);
            s.finish_action(tx);
        })
}

pub(crate) fn view(s: &State, p: Palette, width: f32, _height: f32) -> El {
    let tr = |en, ko, ja| s.lang.translate(en, ko, ja);
    let last = s.usage.history.back().map(|(_, sample)| sample);
    let cpu = last
        .map(|v| format!("{:.1}%", v.cpu))
        .unwrap_or_else(|| "—".into());
    let mem = last.map(|v| memory(v.rss_kb)).unwrap_or_else(|| "—".into());
    let chart_width = (width - 80.).clamp(100., 520.);
    let mut ranges = row().gap(5.);
    for (i, title) in ["5m", "30m", "1h"].into_iter().enumerate() {
        ranges = ranges.child(choice(
            format!("usage-range-{i}"),
            title,
            s.usage.range == i,
            p,
            move |s| s.usage.range = i,
        ));
    }
    let heading = row()
        .center_y()
        .child(bold(
            tr("Resource usage", "리소스 사용량", "リソース使用量"),
            18.,
            p.ink,
        ))
        .child(el().grow(1.))
        .child(button(
            "close-usage",
            tr("Close", "닫기", "閉じる"),
            p,
            |s| s.navigate(crate::Page::Traffic),
        ));
    let scope = tr(
        "Includes BranchQuay and its child processes. Excludes the Docker VM.",
        "BranchQuay와 하위 프로세스의 사용량입니다. Docker VM은 제외됩니다.",
        "BranchQuay と子プロセスの使用量です。Docker VM は含みません。",
    );
    let note = tr(
        "Up to one hour of history. CPU can exceed 100% across cores. Memory shows resident size (RSS).",
        "최근 1시간까지 표시합니다. CPU는 여러 코어를 쓰면 100%를 넘을 수 있습니다. 메모리는 실제 점유량(RSS)입니다.",
        "直近1時間まで表示します。CPU は複数コアで100%を超える場合があります。メモリは常駐サイズ (RSS) です。",
    );
    let memory = tr("Memory", "메모리", "メモリ");
    col()
        .padding(20.)
        .gap(12.)
        .fill(p.card)
        .radius(12.)
        .child(heading)
        .child(label(scope, 12., p.muted).wrap())
        .child(ranges)
        .child(
            col()
                .gap(8.)
                .child(bold(format!("CPU  {cpu}"), 15., p.ink))
                .child(chart(&s.usage, true, chart_width, 72., p)),
        )
        .child(
            col()
                .gap(8.)
                .child(bold(format!("{memory}  {mem}"), 15., p.ink))
                .child(chart(&s.usage, false, chart_width, 72., p)),
        )
        .child(label(note, 11., p.muted).wrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_only_root_and_descendants_even_when_unordered() {
        let rows = "4 2 3.0 30\n9 8 99.0 999\n1 0 1.0 10\n2 1 2.0 20\n";
        let sample = aggregate(rows, 1).unwrap();
        assert_eq!(sample.cpu, 6.0);
        assert_eq!(sample.rss_kb, 60);
        assert!(aggregate(rows, 42).is_none());
    }

    #[test]
    fn history_discards_oldest_samples() {
        let mut usage = Usage::default();
        for i in 0..HISTORY_LIMIT + 5 {
            usage.push(Sample {
                cpu: i as f32,
                rss_kb: 0,
            });
        }
        assert_eq!(usage.history.len(), HISTORY_LIMIT);
        assert_eq!(usage.history.front().unwrap().1.cpu, 5.0);
    }
}

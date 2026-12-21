use crate::{State, design::*};
use rune::{El, PointerEvent, Shape, Tx, canvas, col, el};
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
    hover: Option<f32>,
}

impl Usage {
    #[cfg(any(feature = "preview", test))]
    pub fn demo(&mut self) {
        let now = Instant::now();
        for i in (0..100).rev() {
            if (50..=55).contains(&i) {
                continue;
            }
            let cpu =
                8. + 3. * (i as f32 * 0.47).sin() + if (20..28).contains(&i) { 25. } else { 0. };
            let rss_kb = (235 + (100 - i) / 4 + u64::from(i < 30) * 18) * 1024;
            self.history.push_back((
                now - std::time::Duration::from_secs(3 * i),
                Sample { cpu, rss_kb },
            ));
        }
    }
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

fn seconds(range: usize) -> f64 {
    [300., 1800., 3600.][range.min(2)]
}

fn values(usage: &Usage, now: Instant, cpu: bool) -> Vec<(f64, f32)> {
    let span = seconds(usage.range);
    usage
        .history
        .iter()
        .filter_map(|(at, sample)| {
            let age = now.checked_duration_since(*at)?.as_secs_f64();
            (age <= span).then_some((
                age,
                if cpu {
                    sample.cpu
                } else {
                    sample.rss_kb as f32 / 1024.
                },
            ))
        })
        .collect()
}

fn stats(points: &[(f64, f32)]) -> Option<(f32, f32, f32)> {
    let last = points.last()?.1;
    let sum: f32 = points.iter().map(|(_, value)| value).sum();
    let max = points.iter().map(|(_, value)| *value).fold(0., f32::max);
    Some((last, sum / points.len() as f32, max))
}

fn scale(points: &[(f64, f32)], cpu: bool) -> f32 {
    let peak = points
        .iter()
        .map(|(_, v)| *v)
        .fold(if cpu { 100. } else { 1. }, f32::max);
    let magnitude = 10_f32.powf(peak.log10().floor());
    (peak / magnitude).ceil() * magnitude
}

fn continuous(a: &(f64, f32), b: &(f64, f32)) -> bool {
    a.0 - b.0 <= 9.
}

fn clock_label(now: time::OffsetDateTime, age: f64) -> String {
    let t = now - time::Duration::seconds(age as i64);
    format!("{:02}:{:02}", t.hour(), t.minute())
}

fn graph(
    s: &State,
    p: Palette,
    [width, h]: [f32; 2],
    cpu: bool,
    now: Instant,
    wall: time::OffsetDateTime,
) -> El {
    let points = values(&s.usage, now, cpu);
    let span = seconds(s.usage.range);
    let max = scale(&points, cpu);
    let scale_width = 55. + s.layout.font_size.saturating_sub(13) as f32 * 4.;
    let w = (width - scale_width).max(100.);
    let mut shape = Shape::new();
    for y in [0., h / 2., h] {
        shape = shape.stroke(vec![[0., y], [w, y]], 1., p.line);
    }
    let tone = if cpu { p.accent } else { p.green };
    let xy = |(age, value): (f64, f32)| {
        [
            w * (1. - age as f32 / span as f32),
            h - (value / max * h).clamp(0., h),
        ]
    };
    for segment in points.chunk_by(continuous) {
        let mut line: Vec<_> = segment.iter().copied().map(xy).collect();
        if line.len() == 1 {
            let point = line[0];
            line = vec![[point[0] - 1., point[1]], [point[0] + 1., point[1]]];
        }
        shape = shape.stroke(line, 2., tone);
    }
    let value_label = |v: f32| {
        if cpu {
            format!("{v:.0}%")
        } else {
            format!("{v:.0} MB")
        }
    };
    let summary = stats(&points)
        .map(|(current, avg, max)| {
            format!(
                "{} {}   {} {}   {} {}",
                s.tr("Now", "현재", "現在"),
                value_label(current),
                s.tr("Avg", "평균", "平均"),
                value_label(avg),
                s.tr("Max", "최대", "最大"),
                value_label(max)
            )
        })
        .unwrap_or_else(|| s.tr("No samples", "측정값 없음", "測定値なし").to_owned());
    let hover = s.usage.hover.and_then(|x| {
        let target = (1. - x.clamp(0., 1.)) as f64 * span;
        points
            .iter()
            .min_by(|a, b| (a.0 - target).abs().total_cmp(&(b.0 - target).abs()))
            .filter(|(age, _)| (age - target).abs() <= 6.)
            .map(|(age, v)| format!("{}  {}", clock_label(wall, *age), value_label(*v)))
    });
    if let Some(x) = s.usage.hover {
        let x = x.clamp(0., 1.) * w;
        shape = shape.stroke(vec![[x, 0.], [x, h]], 1., p.muted.alpha(0.6));
    }
    let chart = el()
        .key(if cpu { "usage-cpu" } else { "usage-memory" })
        .role("img")
        .label(summary.clone())
        .size(w, h)
        .child(canvas(shape).size(w, h))
        .on_pointer_move_local(move |s: &mut State, event: PointerEvent, tx: &mut Tx| {
            s.usage.hover = Some((event.x / w).clamp(0., 1.));
            tx.instant();
        })
        .on_hover_change(|s: &mut State, inside, tx: &mut Tx| {
            if !inside {
                s.usage.hover = None;
                tx.instant();
            }
        });
    col()
        .gap(3.)
        .child(
            control_row()
                .child(bold(
                    if cpu {
                        "CPU"
                    } else {
                        s.tr("Memory", "메모리", "メモリ")
                    },
                    13.,
                    p.ink,
                ))
                .child(el().grow(1.))
                .child(label(hover.unwrap_or(summary), 11., p.muted)),
        )
        .child(
            rune::row()
                .gap(5.)
                .child(
                    col()
                        .w(scale_width - 5.)
                        .h(h)
                        .child(label(value_label(max), 10., p.muted))
                        .child(el().grow(1.))
                        .child(label(value_label(0.), 10., p.muted)),
                )
                .child(chart),
        )
        .child(
            control_row()
                .child(el().w(scale_width))
                .child(label(clock_label(wall, span), 10., p.muted))
                .child(el().grow(1.))
                .child(label(clock_label(wall, span / 2.), 10., p.muted))
                .child(el().grow(1.))
                .child(label(clock_label(wall, 0.), 10., p.muted)),
        )
}

pub(crate) fn header(s: &State, p: Palette, compact: bool) -> El {
    let last = s.usage.history.back().map(|(_, sample)| sample);
    let cpu = last
        .map(|v| format!("{:.0}%", v.cpu))
        .unwrap_or_else(|| "—".into());
    let mem = last.map(|v| memory(v.rss_kb)).unwrap_or_else(|| "—".into());
    let title = if compact {
        format!("CPU {cpu}  ·  {mem}")
    } else {
        format!("CPU {cpu}  ·  {} {mem}", s.tr("Memory", "메모리", "メモリ"))
    };
    control_row()
        .key("open-usage")
        .role("button")
        .focusable(true)
        .label(s.tr("Resource usage", "리소스 사용량", "リソース使用量"))
        .help(s.tr("Resource usage", "리소스 사용량", "リソース使用量"))
        .radius(6.)
        .px(5.)
        .hover(p.hover)
        .h(26.)
        .child(label(title, 11., p.muted))
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.navigate(crate::Page::Usage);
            s.finish_action(tx);
        })
}

pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32) -> El {
    let tr = |en, ko, ja| s.lang.translate(en, ko, ja);
    let now = Instant::now();
    let wall = time::OffsetDateTime::now_utc()
        .to_offset(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
    let mut ranges = control_row().gap(5.);
    for (i, title) in ["5m", "30m", "1h"].into_iter().enumerate() {
        ranges = ranges.child(choice(
            format!("usage-range-{i}"),
            title,
            s.usage.range == i,
            p,
            move |s| {
                s.usage.range = i;
                s.usage.hover = None;
            },
        ));
    }
    let extra = s.layout.font_size.saturating_sub(13) as f32;
    let chart_size = [
        width - 40.,
        ((height - 268. - 12. * extra) / 2.).clamp(52., 116.),
    ];
    let header = control_row()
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
            |s| {
                s.navigate(crate::Page::Traffic);
            },
        ));
    let scope = tr(
        "BranchQuay and child processes · Docker VM excluded",
        "BranchQuay와 하위 프로세스 · Docker VM 제외",
        "BranchQuay と子プロセス · Docker VM を除外",
    );
    let note = tr(
        "CPU can exceed 100% across cores. Memory shows resident size (RSS). Gaps indicate missing samples.",
        "CPU는 여러 코어를 사용하면 100%를 넘을 수 있습니다. 메모리는 실제 점유량(RSS)입니다. 측정값이 없는 구간은 비워 둡니다.",
        "CPU は複数コアで100%を超える場合があります。メモリは常駐サイズ (RSS) で、空白は未測定です。",
    );
    col()
        .size(width, height)
        .padding(20.)
        .gap(14.)
        .child(header)
        .child(label(scope, 12., p.muted))
        .child(ranges)
        .child(graph(s, p, chart_size, true, now, wall))
        .child(graph(s, p, chart_size, false, now, wall))
        .child(label(note, 11., p.muted).key("usage-note").wrap())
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
    #[test]
    fn graph_uses_selected_interval_and_preserves_values_over_100_percent() {
        let now = Instant::now();
        let mut usage = Usage::default();
        usage.history.push_back((
            now - std::time::Duration::from_secs(301),
            Sample {
                cpu: 5.,
                rss_kb: 1024,
            },
        ));
        usage.history.push_back((
            now - std::time::Duration::from_secs(20),
            Sample {
                cpu: 150.,
                rss_kb: 2048,
            },
        ));
        usage.history.push_back((
            now,
            Sample {
                cpu: 250.,
                rss_kb: 4096,
            },
        ));
        let points = values(&usage, now, true);
        assert_eq!(points.len(), 2);
        assert_eq!(stats(&points), Some((250., 200., 250.)));
        assert!(scale(&points, true) >= 250.);
        assert_eq!(stats(&values(&usage, now, false)), Some((4., 3., 4.)));
        usage.range = 1;
        assert_eq!(values(&usage, now, true).len(), 3);
    }

    #[test]
    fn empty_graph_has_no_statistics_and_safe_scale() {
        let usage = Usage::default();
        let points = values(&usage, Instant::now(), true);
        assert!(points.is_empty());
        assert_eq!(stats(&points), None);
        assert_eq!(scale(&points, true), 100.);
        assert_eq!(scale(&points, false), 1.);
    }
    #[test]
    fn missing_samples_split_the_line() {
        let points = [(30., 1.), (27., 2.), (9., 3.), (0., 4.)];
        let lengths: Vec<_> = points
            .chunk_by(continuous)
            .map(|segment| segment.len())
            .collect();
        assert_eq!(lengths, vec![2, 2]);
    }
}

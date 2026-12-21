use super::{Selection, endpoint, items, name, string, tcp};
use crate::{State, design::*};
use rune::{Drag, El, LineCap, LoopSpec, Phase, Shape, Tx, canvas, col, el};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Edge<'a> {
    latest: Option<&'a Value>,
    events: Vec<u64>,
    http: u64,
    tcp: u64,
    failures: u64,
    duration_sum: u64,
    duration_count: u64,
}

impl Edge<'_> {
    fn mean_duration_ms(&self) -> Option<u64> {
        self.duration_sum.checked_div(self.duration_count)
    }
}

struct Node<'a> {
    title: &'a str,
    subtitle: &'a str,
    symbol: &'static str,
    running: bool,
}

fn project_title(project: &Value) -> &str {
    let name = string(project, "name");
    let repository = std::path::Path::new(string(project, "repository_path"))
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if repository.is_empty() {
        return name;
    }
    name.strip_prefix(repository)
        .and_then(|suffix| suffix.strip_prefix('-'))
        .filter(|suffix| !suffix.is_empty())
        .unwrap_or(name)
}

#[derive(Default)]
struct Graph<'a> {
    nodes: BTreeMap<&'a str, Node<'a>>,
    edges: BTreeMap<(&'a str, &'a str), Edge<'a>>,
}

impl<'a> Graph<'a> {
    fn from(snapshot: &'a Value) -> Self {
        let mut g = Self::default();
        let projects = items(snapshot, "projects");
        let mut active = BTreeSet::new();
        for e in items(snapshot, "events") {
            let from = string(e, "from");
            let to = string(e, "to");
            if from.is_empty() || to.is_empty() {
                continue;
            }
            active.extend([from, to]);
            let edge = g.edges.entry((from, to)).or_default();
            edge.latest.get_or_insert(e);
            if tcp(e) {
                edge.tcp += 1;
            } else {
                edge.http += 1;
                if e["status"].as_u64().is_some_and(|status| status >= 400) {
                    edge.failures += 1;
                }
                if e["complete"] == true
                    && let Some(ms) = e["duration_ms"].as_u64()
                {
                    edge.duration_sum = edge.duration_sum.saturating_add(ms);
                    edge.duration_count += 1;
                }
            }
            if let Some(id) = e["id"].as_u64() {
                edge.events.push(id);
            }
            for (id, source) in [(from, true), (to, false)] {
                let protocol = string(e, "protocol");
                let is_storage = tcp(e) && !source && super::Filter::Database.accepts(e);
                g.nodes.entry(id).or_insert(Node {
                    title: endpoint(e, source, snapshot),
                    subtitle: if source { "" } else { protocol },
                    symbol: if is_storage {
                        "database"
                    } else if tcp(e) {
                        "box"
                    } else {
                        "web"
                    },
                    running: true,
                });
            }
        }
        for pr in projects {
            let from = string(pr, "id");
            for to in items(pr, "dependency_ids").iter().filter_map(Value::as_str) {
                if projects.iter().any(|p| p["id"] == to)
                    && (pr["running"] == true || active.contains(from))
                    && projects
                        .iter()
                        .any(|p| p["id"] == to && (p["running"] == true || active.contains(to)))
                {
                    active.extend([from, to]);
                    g.edges.entry((from, to)).or_default();
                }
            }
        }
        for pr in projects {
            let id = string(pr, "id");
            if pr["worker_of"].is_string() || (pr["running"] != true && !active.contains(id)) {
                continue;
            }
            g.nodes.insert(
                id,
                Node {
                    title: project_title(pr),
                    subtitle: if string(pr, "branch").is_empty() {
                        string(pr, "framework")
                    } else {
                        string(pr, "branch")
                    },
                    symbol: match string(pr, "runtime") {
                        "compose" | "docker" => "box",
                        "supabase" => "database",
                        _ => "terminal",
                    },
                    running: pr["running"] == true,
                },
            );
        }
        for c in items(snapshot, "containers") {
            if let Some(node) = g.nodes.get_mut(string(c, "id")) {
                node.title = string(c, "name");
                let owner = string(c, "project");
                if node.subtitle.is_empty() && owner != name(snapshot, owner) {
                    node.subtitle = name(snapshot, owner);
                }
            }
        }
        g
    }

    fn add_instances(&mut self, instances: &'a [Value], keys: &'a [String]) {
        for (instance, key) in instances.iter().zip(keys) {
            if string(instance, "status") != "running" {
                continue;
            }
            self.nodes.entry(key.as_str()).or_insert(Node {
                title: string(instance, "name"),
                subtitle: string(instance, "kind"),
                symbol: "database",
                running: true,
            });
        }
    }

    fn resolve_owners(&mut self, snapshot: &'a Value, instances: &'a [Value], keys: &'a [String]) {
        let resolve = |id: &'a str, owner: &'a str| -> &'a str {
            if !items(snapshot, "containers")
                .iter()
                .any(|c| string(c, "id") == id)
            {
                return id;
            }
            let owner = if owner.is_empty() {
                items(snapshot, "containers")
                    .iter()
                    .find(|c| string(c, "id") == id)
                    .map(|c| string(c, "project"))
                    .unwrap_or("")
            } else {
                owner
            };
            if let Some(project) = items(snapshot, "projects")
                .iter()
                .find(|p| string(p, "id") == owner && !owner.is_empty())
            {
                return string(project, "id");
            }
            if let Some((_, key)) = instances.iter().zip(keys).find(|(v, _)| {
                string(v, "name") == owner && !owner.is_empty() && string(v, "status") == "running"
            }) {
                return key.as_str();
            }
            id
        };
        let mut replaced = BTreeSet::new();
        let mut edges = BTreeMap::<(&str, &str), Edge>::new();
        for ((from, to), edge) in std::mem::take(&mut self.edges) {
            let source_owner = edge
                .latest
                .map(|e| string(e, "source_project"))
                .unwrap_or("");
            let target_owner = edge
                .latest
                .map(|e| string(e, "target_project"))
                .unwrap_or("");
            let source = resolve(from, source_owner);
            let target = resolve(to, target_owner);
            // Two sockets in the same Compose stack still have different endpoints.
            let (source, target) = if source == target && from != to {
                (from, to)
            } else {
                (source, target)
            };
            if source != from {
                replaced.insert(from);
            }
            if target != to {
                replaced.insert(to);
            }
            let merged = edges.entry((source, target)).or_default();
            merged.events.extend(edge.events);
            merged.http += edge.http;
            merged.tcp += edge.tcp;
            merged.failures += edge.failures;
            merged.duration_sum = merged.duration_sum.saturating_add(edge.duration_sum);
            merged.duration_count += edge.duration_count;
            if edge.latest.and_then(|e| e["id"].as_u64())
                > merged.latest.and_then(|e| e["id"].as_u64())
            {
                merged.latest = edge.latest;
            }
        }
        self.edges = edges;
        for project in items(snapshot, "projects") {
            let id = string(project, "id");
            if self.edges.keys().any(|(a, b)| *a == id || *b == id) {
                self.nodes.entry(id).or_insert(Node {
                    title: project_title(project),
                    subtitle: string(project, "branch"),
                    symbol: "terminal",
                    running: project["running"] == true,
                });
            }
        }
        for id in replaced {
            if !self.edges.keys().any(|(a, b)| *a == id || *b == id) {
                self.nodes.remove(id);
            }
        }
    }

    fn lane(&self, id: &str, snapshot: &Value) -> usize {
        if id.eq_ignore_ascii_case("browser") || id.eq_ignore_ascii_case("client") {
            return 0;
        }
        if self.nodes[id].symbol == "database" || id.starts_with("service:") {
            return 3;
        }
        if let Some(project) = items(snapshot, "projects")
            .iter()
            .find(|p| string(p, "id") == id)
        {
            let framework = string(project, "framework").to_ascii_lowercase();
            if ["next", "vite", "nuxt", "react", "vue", "astro", "static"]
                .iter()
                .any(|f| framework.contains(f))
            {
                return 1;
            }
            return 2;
        }
        if self.edges.keys().any(|(from, _)| *from == id) {
            2
        } else {
            3
        }
    }

    fn columns(&self, snapshot: &Value) -> [Vec<&'a str>; 4] {
        let mut cols = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for &id in self.nodes.keys() {
            cols[self.lane(id, snapshot)].push(id);
        }
        for lane in &mut cols {
            lane.sort_by_key(|id| self.nodes[id].title);
        }
        cols
    }
}

fn edge_caption(edge: &Edge<'_>, s: &State) -> String {
    if edge.latest.is_none() {
        return s.tr("Needs", "의존", "依存").into();
    }
    let mut caption = String::new();
    if edge.http > 0 {
        caption = format!("HTTP {}", edge.http);
        if edge.failures > 0 {
            caption.push_str(&format!(
                " · {} {}",
                edge.failures,
                s.tr("failed", "실패", "失敗")
            ));
        }
        if let Some(ms) = edge.mean_duration_ms() {
            caption.push_str(&format!(" · {} {ms} ms", s.tr("avg", "평균", "平均"),));
        }
    }
    if edge.tcp > 0 {
        if !caption.is_empty() {
            caption.push_str(" · ");
        }
        caption.push_str(&format!("TCP {}", edge.tcp));
    }
    caption
}

fn local_address(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn intersect(from: [f32; 2], to: [f32; 2], width: f32, height: f32) -> [f32; 2] {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let scale = 0.5 / ((dx.abs() / width).max(dy.abs() / height)).max(0.001);
    [from[0] + dx * scale, from[1] + dy * scale]
}

fn zoom_at(pan: [f32; 2], anchor: [f32; 2], ratio: f32) -> [f32; 2] {
    [
        anchor[0] + (pan[0] - anchor[0]) * ratio,
        anchor[1] + (pan[1] - anchor[1]) * ratio,
    ]
}

fn reveal_axis(pan: f32, center: f32, half: f32, extent: f32) -> f32 {
    if center - half < 0. {
        pan + half - center
    } else if center + half > extent {
        pan + extent - center - half
    } else {
        pan
    }
}

fn curve(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

fn moving_dot(flight: &super::Flight, start: [f32; 2], delta: [f32; 2], p: Palette) -> El {
    const SIZE: f32 = 9.;
    const PERIOD: f64 = super::FLIGHT.as_secs_f64();
    const PULSE: &[rune::Beat] = &[
        rune::Beat::new(0.).opacity(0.).scale(0.55),
        rune::Beat::new(PERIOD * 0.12),
        rune::Beat::new(PERIOD * 0.85),
        rune::Beat::new(PERIOD).opacity(0.).scale(0.55),
    ];
    let delay = flight.delay.as_secs_f64();
    let slide = |x, y, easing| LoopSpec {
        delay,
        ..LoopSpec::slide(PERIOD, [0., 0.], [x, y])
            .easing(easing)
            .follow_clock(true)
    };
    // The edge uses linear x and smoothstep y. Both transforms run on Rune's animation clock.
    el().key(format!("flow-{}", flight.id))
        .absolute(start[0] - SIZE / 2., start[1] - SIZE / 2.)
        .size(SIZE, SIZE)
        .looping(slide(delta[0] / SIZE, 0., rune::Easing::LINEAR))
        .loop_times(1)
        .child(
            el().size(SIZE, SIZE)
                .looping(slide(
                    0.,
                    delta[1] / SIZE,
                    rune::Easing::cubic(1. / 3., 0., 2. / 3., 1.),
                ))
                .loop_times(1)
                .child(
                    el().key(format!("flow-dot-{}", flight.id))
                        .size(SIZE, SIZE)
                        .radius(SIZE / 2.)
                        .fill(flight.kind.color(p))
                        .border(1.2, p.card)
                        .looping(
                            LoopSpec::sequence(rune::Sequence::new(PULSE).delay(delay))
                                .follow_clock(true),
                        ),
                ),
        )
}

pub(super) fn view(s: &State, p: Palette, w: f32, h: f32, animate: bool) -> El {
    let instances = items(s.services.data(), "instances");
    let instance_keys: Vec<String> = instances
        .iter()
        .map(|v| format!("service:{}", string(v, "id")))
        .collect();
    let mut graph = Graph::from(&s.snapshot);
    graph.add_instances(instances, &instance_keys);
    graph.resolve_owners(&s.snapshot, instances, &instance_keys);
    let mut stage = el().key("flow-graph").size(w, h).clip_soft(0.).fill(p.bg);
    if graph.nodes.is_empty() {
        return stage.center().child(
            col()
                .center()
                .gap(8.)
                .child(icon("traffic", 32., p.muted))
                .child(bold(
                    s.tr(
                        "No connections yet",
                        "아직 연결이 없습니다",
                        "接続はまだありません",
                    ),
                    15.,
                    p.ink,
                ))
                .child(label(
                    s.tr(
                        "Select a project on the left and start it to see its traffic.",
                        "왼쪽에서 프로젝트를 선택하고 실행하면 연결이 표시됩니다.",
                        "左側でプロジェクトを選んで起動すると接続が表示されます。",
                    ),
                    12.5,
                    p.muted,
                ))
                .child(if items(&s.snapshot, "projects").is_empty() {
                    button(
                        "flow-choose-folder",
                        s.tr("Choose folder", "폴더 선택", "フォルダーを選択"),
                        p,
                        State::pick_folder,
                    )
                } else {
                    el()
                }),
        );
    }
    let t = &s.traffic;
    let cols = graph.columns(&s.snapshot);
    let rows = cols.iter().map(Vec::len).max().unwrap_or(1);
    let x_step = 268.;
    let y_step = 80.;
    let lanes = cols.iter().filter(|col| !col.is_empty()).count();
    let lane_span = x_step * lanes.saturating_sub(1) as f32;
    let fit = ((w - 40.) / (162. + lane_span))
        .min((h - 24.) / (y_step * rows as f32))
        .clamp(0.44, 1.08);
    let scale = if t.zoom <= 0. {
        fit
    } else {
        t.zoom.clamp(0.42, 2.2)
    };
    let (nw, nh) = (162. * scale, 53. * scale);
    let lane_x = |index: usize| {
        let slot = cols[..index].iter().filter(|col| !col.is_empty()).count();
        w / 2. + (slot as f32 * x_step - lane_span / 2.) * scale
    };
    let single_site = (graph.nodes.len() == 1 && h >= nh + 2. * CONTROL_HEIGHT + 30.)
        .then(|| {
            let (&id, node) = graph.nodes.iter().next()?;
            Some((id, node, crate::projects::lookup(s, id)?))
        })
        .flatten();
    let single_y = if single_site.is_some() {
        ((h - CONTROL_HEIGHT - 10.) / 2.).min(h - nh / 2. - 2. * CONTROL_HEIGHT - 22.)
    } else {
        h / 2.
    };
    let xmax = (lane_span * scale + nw - w + 40.).max(0.) * 0.5;
    let ymax = (rows as f32 * y_step * scale - h + 24.).max(0.) * 0.5;
    let mut pan = [t.pan[0].clamp(-xmax, xmax), t.pan[1].clamp(-ymax, ymax)];
    if t.follow_selection
        && let Some(id) = t.node()
    {
        for (i, column) in cols.iter().enumerate() {
            if let Some(j) = column.iter().position(|key| *key == id) {
                let x = lane_x(i) + pan[0];
                let y =
                    h / 2. + pan[1] + (j as f32 - (column.len() - 1) as f32 / 2.) * y_step * scale;
                pan[0] = reveal_axis(pan[0], x, nw / 2., w).clamp(-xmax, xmax);
                pan[1] = reveal_axis(pan[1], y, nh / 2., h).clamp(-ymax, ymax);
            }
        }
    }
    stage = stage
        .on_wheel(move |s: &mut State, e, tx: &mut Tx| {
            let current = if s.traffic.zoom <= 0. {
                fit
            } else {
                s.traffic.zoom
            };
            let next = (current * (e.dy * 0.002).exp()).clamp(0.42, 2.2);
            s.traffic.pan = zoom_at(pan, [e.x - w / 2., e.y - h / 2.], next / current);
            s.traffic.zoom = next;
            s.traffic.follow_selection = false;
            tx.instant();
            true
        })
        .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| {
            if d.phase == Phase::Down {
                s.traffic.follow_selection = false;
                d.data_xy = pan;
            }
            s.traffic.pan = [
                (d.data_xy[0] + d.dx).clamp(-xmax, xmax),
                (d.data_xy[1] + d.dy).clamp(-ymax, ymax),
            ];
        });
    let mut pos = BTreeMap::new();
    for (i, column) in cols.iter().enumerate() {
        let x = lane_x(i) + pan[0];
        for (j, &key) in column.iter().enumerate() {
            let y = h / 2. + pan[1] + (j as f32 - (column.len() - 1) as f32 / 2.) * y_step * scale;
            pos.insert(
                key,
                if graph.nodes.len() == 1 {
                    [w / 2. + pan[0], single_y + pan[1]]
                } else {
                    [x, y]
                },
            );
        }
    }
    if graph.nodes.len() > 1 {
        for (i, title) in [
            s.tr("Clients", "클라이언트", "クライアント"),
            s.tr("Frontends", "프론트엔드", "フロントエンド"),
            s.tr("APIs", "API", "API"),
            s.tr(
                "Databases & external",
                "데이터베이스 및 외부",
                "データベース・外部",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if cols[i].is_empty() {
                continue;
            }
            let x = lane_x(i) + pan[0];
            stage = stage.child(
                label(title, 10. * scale.clamp(0.7, 1.), p.muted)
                    .key(format!("lane-{i}"))
                    .absolute(x - nw / 2., 8.),
            );
        }
    }
    let request_edge = t.selected.and_then(|id| {
        graph
            .edges
            .iter()
            .find_map(|(endpoints, edge)| edge.events.contains(&id).then_some(*endpoints))
    });
    let mut shape = Shape::new();
    let mut markers = Vec::new();
    let now = t.motion_time();
    let mut dots = Vec::new();
    for (&(from, to), edge) in &graph.edges {
        let a = pos[from];
        let b = pos[to];
        let request_selected = request_edge == Some((from, to));
        let selected = if request_edge.is_some() {
            request_selected
        } else {
            matches!(&t.selection,Selection::Edge(x,y) if x==from && y==to)
        };
        let recent = edge.latest;
        let direct = recent.is_some_and(tcp);
        let tone = if recent.is_none() {
            p.muted
        } else if edge.failures > 0 {
            p.red
        } else if edge
            .mean_duration_ms()
            .is_some_and(|ms| ms >= super::query::SLOW_MS)
        {
            p.orange
        } else if direct {
            p.green
        } else {
            p.accent
        };
        let related = if request_edge.is_some() {
            request_selected
        } else {
            match &t.selection {
                Selection::Node(id) => {
                    id == from
                        || id == to
                        || recent.is_some_and(|e| {
                            string(e, "source_project") == id || string(e, "target_project") == id
                        })
                }
                Selection::Edge(a, b) => a == from && b == to,
                _ => true,
            }
        };
        let color = if selected {
            tone
        } else {
            tone.alpha(if related { 0.65 } else { 0.16 })
        };
        let mut start = intersect(a, b, nw, nh);
        let mut stop = intersect(b, a, nw, nh);
        let mut mid = [(start[0] + stop[0]) / 2., (start[1] + stop[1]) / 2.];
        if from == to {
            start = [a[0] + nw * 0.25, a[1] - nh / 2.];
            stop = [a[0] - nw * 0.25, a[1] - nh / 2.];
            mid = [a[0], start[1] - 15.];
            shape = shape.stroke(
                vec![start, [start[0], mid[1]], [stop[0], mid[1]], stop],
                1.5,
                color,
            );
        } else {
            let shift = if graph.edges.contains_key(&(to, from)) {
                if from < to { -11. } else { 11. }
            } else {
                0.
            };
            start[1] += shift;
            stop[1] += shift;
            mid[1] += shift;
            let dx = stop[0] - start[0];
            let dy = stop[1] - start[1];
            let distance = dx.hypot(dy).max(0.1);
            let (ux, uy) = (dx / distance, dy / distance);
            if recent.is_none() {
                for step in (0..distance as usize).step_by(10) {
                    let length = (step as f32 + 5.).min(distance);
                    shape = shape.line(
                        [start[0] + ux * step as f32, start[1] + uy * step as f32],
                        [start[0] + ux * length, start[1] + uy * length],
                        1.4,
                        LineCap::Round,
                        color,
                    );
                }
            } else {
                let points: Vec<_> = (0..=24)
                    .map(|i| {
                        let t = i as f32 / 24.;
                        [start[0] + dx * t, start[1] + dy * curve(t)]
                    })
                    .collect();
                let weight = (edge.events.len() as f32 + 1.).log2().min(5.) * 0.28;
                shape = shape.stroke(
                    points,
                    if selected { 2.8 + weight } else { 1.3 + weight },
                    color,
                );
            }
            let (arrow_x, arrow_y) = if recent.is_some() && dx.abs() > 0.1 {
                (dx.signum(), 0.)
            } else {
                (ux, uy)
            };
            shape = shape.fill(
                vec![
                    stop,
                    [
                        stop[0] - arrow_x * 8. + arrow_y * 4.,
                        stop[1] - arrow_y * 8. - arrow_x * 4.,
                    ],
                    [
                        stop[0] - arrow_x * 8. - arrow_y * 4.,
                        stop[1] - arrow_y * 8. + arrow_x * 4.,
                    ],
                ],
                color,
            );
            if animate && recent.is_some() && !t.flights.is_empty() {
                for flight in t
                    .flights
                    .iter()
                    .filter(|flight| {
                        flight.start + super::FLIGHT > now
                            && ((flight.from == from && flight.to == to)
                                || edge.events.contains(&flight.id))
                    })
                    .take(super::PER_ROUTE)
                {
                    dots.push(moving_dot(flight, start, [dx, dy], p));
                }
            }
        }
        let source = from.to_owned();
        let target = to.to_owned();
        let select = move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.select_edge(&source, &target);
        };
        let caption = edge_caption(edge, s);
        let show_caption = related && (t.has_selection() || t.selected.is_some());
        let room = ((stop[0] - start[0]).abs() - 10.).max(36.);
        let badge = if caption.chars().count() as f32 * 6.5 + 14. <= room {
            caption.clone()
        } else if edge.failures > 0 {
            format!(
                "{} / {} {}",
                edge.failures,
                edge.http,
                s.tr("failed", "실패", "失敗")
            )
        } else if let Some(ms) = edge.mean_duration_ms()
            && room >= 82.
        {
            format!("{} · {ms} ms", edge.http)
        } else if edge.http > 0 {
            format!("HTTP {}", edge.http)
        } else {
            caption.clone()
        };
        let badge_w = (badge.chars().count() as f32 * 6.5 + 14.).min(room);
        let badge = if badge_w < 65. && edge.latest.is_some() {
            edge.events.len().to_string()
        } else {
            badge
        };
        if show_caption && from != to && recent.is_some() {
            markers.push(
                el().key(format!("edge-line-{from}-{to}"))
                    .absolute(mid[0] - badge_w / 2., mid[1] - 10.)
                    .size(badge_w, 20.)
                    .help(caption.clone())
                    .on_press(select.clone()),
            );
            let dx = (stop[0] - start[0]).abs();
            let dy = stop[1] - start[1];
            if dx < badge_w {
                mid[0] += (dx + badge_w) * 0.5 + 7.;
            } else {
                // Clear the curve at the outer edge of the badge, including the moving dot.
                let t = ((badge_w * 0.5 + 5.) / dx + 0.5).min(1.);
                let offset = 17. + dy.abs() * (curve(t) - 0.5);
                let below = if graph.edges.contains_key(&(to, from)) {
                    from > to
                } else {
                    dy > 0.
                };
                let below = mid[1] < offset + 20. || (below && mid[1] + offset < h - 10.);
                mid[1] += if below { offset } else { -offset };
            }
        }
        markers.push(
            control_row()
                .key(format!("edge-{from}-{to}"))
                .role("button")
                .focusable(true)
                .label(format!(
                    "{} → {} · {caption}",
                    graph.nodes[from].title, graph.nodes[to].title
                ))
                .absolute(mid[0] - badge_w * 0.5, mid[1] - 10.)
                .size(badge_w, 20.)
                .radius(10.)
                .fill(if show_caption {
                    p.card
                } else {
                    p.card.alpha(0.01)
                })
                .border(if show_caption { 1. } else { 0. }, color)
                .center()
                .help(caption.clone())
                .hover(tone.alpha(0.12))
                .on_press(select)
                .child(if show_caption {
                    label(badge, 10.5, if edge.failures > 0 { p.red } else { p.ink })
                        .key(format!("edge-label-{from}-{to}"))
                } else {
                    el()
                }),
        );
    }
    stage = stage.child(canvas(shape).key("connections").absolute(0., 0.).size(w, h));
    for marker in markers.into_iter().chain(dots) {
        stage = stage.child(marker);
    }
    for (&id, node) in &graph.nodes {
        let [x, y] = pos[id];
        if x + nw * 0.5 < 0. || x - nw * 0.5 > w || y + nh * 0.5 < 0. || y - nh * 0.5 > h {
            continue;
        }
        let key = id.to_owned();
        let request_node = request_edge.is_some_and(|(from, to)| from == id || to == id);
        let selected = if request_edge.is_some() {
            request_node
        } else {
            matches!(&t.selection,Selection::Node(active) if active==id)
        };
        let title = match id {
            "Browser" => s.tr("Browser", "브라우저", "ブラウザ"),
            "Client" => s.tr("Client", "클라이언트", "クライアント"),
            _ => node.title,
        };
        let related = if request_edge.is_some() {
            request_node
        } else {
            match &t.selection {
                Selection::All => true,
                Selection::Node(active) => {
                    active == id
                        || graph.edges.iter().any(|(&(from, to), edge)| {
                            (from == id || to == id)
                                && (from == active
                                    || to == active
                                    || edge.latest.is_some_and(|e| {
                                        string(e, "source_project") == active
                                            || string(e, "target_project") == active
                                    }))
                        })
                }
                Selection::Edge(from, to) => from == id || to == id,
            }
        };
        let opacity = if related { 1. } else { 0.35 };
        let color = if node.symbol == "database" {
            p.green
        } else {
            p.accent
        };
        let f = scale.clamp(0.70, 1.3);
        let mut labels =
            col()
                .min_w(0.)
                .grow(1.)
                .gap(2.)
                .child(bold(title, 13. * f, p.ink.alpha(opacity)));
        if !node.subtitle.is_empty() {
            labels = labels.child(label(node.subtitle, 11. * f, p.muted.alpha(opacity)));
        }
        let mut card = control_row()
            .key(format!("node-{id}"))
            .role("button")
            .label(title.to_owned())
            .focusable(true)
            .absolute(x - nw / 2., y - nh / 2.)
            .size(nw, nh)
            .px(10. * f)
            .gap(7. * f)
            .radius(11. * f)
            .fill(if selected { p.soft } else { p.card })
            .hover(p.hover)
            .border(
                if selected { 1.6 } else { 1. },
                if selected { p.accent } else { p.line },
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                tx.instant();
                s.select_node(&key);
            });
        if scale > 0.6 {
            let size = 19. * f;
            let logo = if let Some(site) = crate::projects::lookup(s, id) {
                crate::technology::project(site, size, p.dark, opacity)
            } else {
                crate::technology::logo(node.subtitle, size, p.dark, opacity)
            };
            card =
                card.child(logo.unwrap_or_else(|| icon(node.symbol, size, color.alpha(opacity))));
        }
        stage = stage.child(card.child(labels).child(el().size(6., 6.).radius(3.).fill(
            if node.running {
                p.green
            } else {
                p.muted.alpha(0.45)
            },
        )));
    }
    if xmax >= 0.5 || ymax >= 0.5 {
        let map_width = lane_span * scale + nw;
        let map_height = (y_step * scale * rows as f32).max(1.);
        let mut overview = el()
            .key("flow-overview")
            .absolute(w - 116., h - 74.)
            .size(106., 64.)
            .radius(6.)
            .fill(p.card)
            .border(1., p.line)
            .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
                if d.phase == Phase::Down {
                    d.data_xy = pan;
                }
                s.traffic.follow_selection = false;
                s.traffic.pan = [
                    (d.data_xy[0] - d.dx * map_width / 92.).clamp(-xmax, xmax),
                    (d.data_xy[1] - d.dy * map_height / 50.).clamp(-ymax, ymax),
                ];
                tx.instant();
            });
        let view_width = (w / map_width * 92.).clamp(3., 92.);
        let view_height = (h / map_height * 50.).clamp(3., 50.);
        let view_x = (51. - pan[0] / map_width * 92. - view_width / 2.).clamp(5., 97. - view_width);
        let view_y =
            (30. - pan[1] / map_height * 50. - view_height / 2.).clamp(5., 55. - view_height);
        overview = overview.child(
            el().key("flow-viewport")
                .absolute(view_x, view_y)
                .size(view_width, view_height)
                .radius(3.)
                .border(1., p.accent.alpha(0.65)),
        );
        for (&id, point) in &pos {
            let x = ((point[0] - pan[0] - w / 2.) / map_width + 0.5).clamp(0., 1.);
            let y = ((point[1] - pan[1] - h / 2.) / map_height + 0.5).clamp(0., 1.);
            overview = overview.child(
                el().key(format!("overview-{id}"))
                    .absolute(5. + x * 92., 5. + y * 50.)
                    .size(4., 4.)
                    .radius(2.)
                    .fill(if t.node() == Some(id) {
                        p.red
                    } else {
                        p.accent
                    }),
            );
        }
        stage = stage.child(overview);
    }
    if let Some((id, node, site)) = single_site {
        let id = id.to_owned();
        let title = node.title.to_owned();
        let url = string(site, "url").to_owned();
        let mut actions = control_row()
            .key("flow-single-actions")
            .absolute(0., single_y + nh / 2. + 10.)
            .size(w, CONTROL_HEIGHT)
            .center()
            .gap(5.);
        if local_address(&url) {
            let open_id = id.clone();
            actions = actions.child(button(
                "flow-open-local",
                s.tr("Open address", "주소 열기", "アドレスを開く"),
                p,
                move |s| {
                    if crate::projects::lookup(s, &open_id)
                        .is_some_and(|site| site["trusted"] == true && string(site, "url") == url)
                    {
                        s.open_url(&url);
                    } else if crate::projects::lookup(s, &open_id).is_some() {
                        s.review = Some(open_id.clone());
                        s.navigate(crate::Page::Trust);
                    }
                },
            ));
        }
        actions = actions.child(button(
            "flow-open-log",
            s.tr("Logs", "로그", "ログ"),
            p,
            move |s| s.open_logs(&id, &title),
        ));
        stage = stage.child(actions);
    }
    stage.child(
        control_row()
            .key("flow-zoom-controls")
            .absolute(10., h - CONTROL_HEIGHT - 8.)
            .h(CONTROL_HEIGHT)
            .gap(3.)
            .child(button("flow-zoom-out", "−", p, move |s| {
                let zoom = if s.traffic.zoom <= 0. {
                    fit
                } else {
                    s.traffic.zoom
                };
                s.traffic.pan = zoom_at(pan, [0., 0.], (zoom / 1.2).max(0.42) / zoom);
                s.traffic.follow_selection = false;
                s.traffic.zoom = (zoom / 1.2).max(0.42);
            }))
            .child(
                control_row()
                    .w(46. + s.layout.font_size.saturating_sub(13) as f32 * 3.)
                    .h(CONTROL_HEIGHT)
                    .center()
                    .child(
                        label(format!("{:.0}%", scale * 100.), 12., p.ink).key("flow-zoom-percent"),
                    ),
            )
            .child(button("flow-zoom-in", "+", p, move |s| {
                let zoom = if s.traffic.zoom <= 0. {
                    fit
                } else {
                    s.traffic.zoom
                };
                s.traffic.pan = zoom_at(pan, [0., 0.], (zoom * 1.2).min(2.2) / zoom);
                s.traffic.follow_selection = false;
                s.traffic.zoom = (zoom * 1.2).min(2.2);
            }))
            .child(button(
                "flow-fit",
                s.tr("Fit", "맞춤", "フィット"),
                p,
                |s| {
                    s.traffic.zoom = 0.;
                    s.traffic.pan = [0., 0.];
                    s.traffic.follow_selection = false;
                },
            ))
            .child(button("flow-actual", "1:1", p, |s| {
                s.traffic.zoom = 1.;
                s.traffic.pan = [0., 0.];
                s.traffic.follow_selection = false;
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn graph_retains_event_ids_and_unobserved_dependencies() {
        let snapshot = json!({"projects":[
            {"id":"a","name":"App","running":true,"dependency_ids":["b"]},
            {"id":"b","name":"DB","running":true}],
            "events":[{"id":2,"from":"Browser","to":"a"}, {"id":1,"from":"Browser","to":"a"}]});
        let graph = Graph::from(&snapshot);
        assert_eq!(graph.edges[&("Browser", "a")].events, vec![2, 1]);
        assert_eq!(graph.edges[&("Browser", "a")].latest.unwrap()["id"], 2);
        assert!(graph.edges[&("a", "b")].latest.is_none());
    }
    #[test]
    fn edge_statistics_keep_protocols_failures_and_completed_durations() {
        let snapshot = json!({"events":[
            {"id":3,"from":"a","to":"b","kind":"tcp","protocol":"PostgreSQL"},
            {"id":2,"from":"a","to":"b","status":503,"complete":true,"duration_ms":700},
            {"id":1,"from":"a","to":"b","status":200,"complete":true,"duration_ms":300},
            {"id":0,"from":"a","to":"b","complete":false,"duration_ms":9999}
        ]});
        let graph = Graph::from(&snapshot);
        let edge = &graph.edges[&("a", "b")];
        assert_eq!((edge.http, edge.tcp, edge.failures), (3, 1, 1));
        assert_eq!((edge.duration_sum, edge.duration_count), (1000, 2));
        assert_eq!(
            edge_caption(edge, &State::default()),
            "HTTP 3 · 1 failed · avg 500 ms · TCP 1"
        );
    }

    #[test]
    fn project_title_removes_only_the_known_repository_prefix() {
        assert_eq!(
            project_title(&json!({"name":"studio-api", "repository_path":"/repos/studio"})),
            "api"
        );
        assert_eq!(
            project_title(&json!({"name":"studio2-api", "repository_path":"/repos/studio"})),
            "studio2-api"
        );
        assert_eq!(project_title(&json!({"name":"api"})), "api");
    }

    #[test]
    fn local_actions_exclude_cloud_and_non_http_addresses() {
        assert!(local_address("http://app.localhost:47100/"));
        assert!(local_address("https://127.0.0.1/"));
        assert!(local_address("http://[::1]/"));
        assert!(!local_address("https://supabase.com/dashboard"));
        assert!(!local_address("https://localhost.example/"));
        assert!(!local_address("file:///tmp/test"));
    }

    #[test]
    fn single_untrusted_project_requires_review_before_opening() {
        use rune::{Env, Runtime};
        let state = State {
            snapshot: json!({"projects":[{"id":"app","name":"App","path":"/app","running":true,"trusted":false,"url":"http://app.localhost/"}],"events":[]}),
            ..Default::default()
        };
        let mut runtime = Runtime::new(
            state,
            crate::view,
            (1280., 820.),
            Env {
                system_dark: false,
                scale: 2.,
            },
        );
        runtime.frame(0.);
        let (x, y) = runtime
            .find("flow-open-local")
            .expect("single project action");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.05);
        assert_eq!(runtime.state.page, crate::Page::Trust);
        assert_eq!(runtime.state.review.as_deref(), Some("app"));
    }

    #[test]
    fn zoom_preserves_pointer_and_reveal_moves_only_offscreen_nodes() {
        assert_eq!(zoom_at([20., -10.], [100., 50.], 2.), [-60., -70.]);
        assert_eq!(reveal_axis(10., 50., 10., 100.), 10.);
        assert_eq!(reveal_axis(10., 5., 10., 100.), 15.);
        assert_eq!(reveal_axis(10., 98., 10., 100.), 2.);
    }
    #[test]
    fn idle_projects_are_hidden_without_traffic() {
        let snapshot = json!({"projects":[{"id":"idle","name":"Idle"}],"events":[]});
        assert!(Graph::from(&snapshot).nodes.is_empty());
    }

    #[test]
    fn idle_dependencies_do_not_create_unrelated_nodes() {
        let snapshot =
            json!({"projects":[{"id":"a","dependency_ids":["b"]},{"id":"b"}],"events":[]});
        assert!(Graph::from(&snapshot).nodes.is_empty());
    }

    #[test]
    fn only_running_managed_instances_are_visible() {
        let snapshot = json!({});
        let instances = vec![
            json!({"id":"1","name":"DB","kind":"postgres","status":"running"}),
            json!({"id":"2","status":"stopped"}),
        ];
        let keys = vec!["service:1".to_owned(), "service:2".to_owned()];
        let mut graph = Graph::from(&snapshot);
        graph.add_instances(&instances, &keys);
        assert!(graph.nodes.contains_key("service:1"));
        assert!(!graph.nodes.contains_key("service:2"));
    }

    #[test]
    fn framework_sets_lane_independent_of_request_depth() {
        let snapshot = json!({"projects":[{"id":"ui","name":"Studio","framework":"Next.js","running":true},{"id":"api","name":"API","framework":"Go","running":true}],"events":[{"from":"Browser","to":"ui"},{"from":"ui","to":"api"}]});
        let graph = Graph::from(&snapshot);
        assert_eq!(graph.lane("Browser", &snapshot), 0);
        assert_eq!(graph.lane("ui", &snapshot), 1);
        assert_eq!(graph.lane("api", &snapshot), 2);
    }

    #[test]
    fn container_owners_resolve_to_site_and_managed_instance() {
        let snapshot = json!({"projects":[{"id":"site","running":true}],"containers":[{"id":"app-container","project":"site"},{"id":"db-container","project":"db"}],"events":[{"from":"app-container","to":"db-container","source_project":"site","target_project":"db","kind":"tcp"}]});
        let instances = vec![json!({"id":"123","name":"db","kind":"postgres","status":"running"})];
        let keys = vec!["service:123".to_owned()];
        let mut graph = Graph::from(&snapshot);
        graph.add_instances(&instances, &keys);
        graph.resolve_owners(&snapshot, &instances, &keys);
        assert!(graph.edges.contains_key(&("site", "service:123")));
        assert!(!graph.nodes.contains_key("app-container"));
        assert!(!graph.nodes.contains_key("db-container"));
    }

    #[test]
    fn peers_in_the_same_compose_project_remain_distinct() {
        let state = json!({"projects":[{"id":"site","name":"Demo","running":true}],
            "containers":[{"id":"client","project":"site","name":"client"},{"id":"db","project":"site","name":"db"}],
            "events":[{"id":1,"from":"client","to":"db","kind":"tcp","source_project":"site","target_project":"site","protocol":"PostgreSQL"}]});
        let mut graph = Graph::from(&state);
        graph.resolve_owners(&state, &[], &[]);
        assert!(graph.edges.contains_key(&("client", "db")));
        assert!(!graph.edges.contains_key(&("site", "site")));
    }
    #[test]
    fn direct_clients_and_cyclic_dependencies_have_stable_positions() {
        let state = json!({"projects":[{"id":"x","name":"X","running":true,"dependency_ids":["y"]},{"id":"y","name":"Y","running":true,"dependency_ids":["x"]}],"events":[{"id":9,"from":"worker","to":"store","kind":"tcp","source_name":"Worker","target_name":"Store","protocol":"PostgreSQL"}]});
        let graph = Graph::from(&state);
        let columns = graph.columns(&state);
        assert_eq!(columns.iter().flatten().count(), 4);
        assert_eq!(columns, graph.columns(&state));
        assert_eq!(graph.nodes["store"].symbol, "database");
        assert_eq!(graph.nodes["worker"].title, "Worker");
    }
}

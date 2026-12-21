use super::*;

type Scene = (&'static str, fn(&mut State));
pub const SCENES: &[Scene] = &[
    ("projects", projects),
    ("traffic", traffic),
    ("developer", developer),
    ("resources", |s| {
        developer(s);
        s.navigate(Page::Usage);
    }),
    ("incoming", |s| {
        developer(s);
        let mut next = s.snapshot.clone();
        for e in next["events"].as_array_mut().unwrap() {
            e["id"] = json!(e["id"].as_u64().unwrap() + 100);
        }
        s.update_snapshot(next);
    }),
    ("single", |s| {
        projects(s);
        s.services
            .receive("services/list", json!({"docker":true,"instances":[]}));
        let mut next = s.snapshot.clone();
        next["projects"].as_array_mut().unwrap().truncate(1);
        s.update_snapshot(next);
        s.select_node("studio");
    }),
    ("import-preview", |s| {
        developer(s);
        import::begin(s, "/Projects/Studio".into());
        let sites: Vec<_> = projects::sites(s).iter().take(4).cloned().collect();
        import::receive(
            s,
            Ok(
                json!({"path":"/Projects/Studio","depth":2,"counts":{"repositories":1,"checkouts":2,"apps":4},"projects":sites}),
            ),
        );
    }),
    ("workspace", |s| {
        traffic(s);
        s.select_node("studio");
    }),
    ("palette", |s| {
        traffic(s);
        s.navigate(Page::Jump);
    }),
    ("logs", |s| {
        traffic(s);
        s.select_node("studio");
        s.open_logs("studio", "Studio");
        s.projects.logs(
            "studio",
            json!({"logs":"Ready in 840 ms\nGET /dashboard 200 · 18 ms"}),
        );
    }),
    ("environment", |s| {
        traffic(s);
        s.select_node("studio");
        environment::open(s, "studio");
        s.env.receive("env/read", json!({"file":".env.local","content":"APP_MODE=development\nLOCAL_PORT=3000\nCACHE_HOST=127.0.0.1\nCACHE_PORT=6379\n"}));
    }),
    ("idle", |s| {
        projects(s);
        let mut snapshot = s.snapshot.clone();
        for site in snapshot["projects"].as_array_mut().unwrap() {
            site["running"] = json!(false);
            site["trusted"] = json!(false);
            site["seconds_left"] = Value::Null;
        }
        s.services
            .receive("services/list", json!({"docker":true, "instances":[]}));
        s.update_snapshot(snapshot);
        s.select_node("studio");
    }),
    ("folders", |s| {
        projects(s);
        crate::projects::folder(s);
    }),
    ("request", |s| inspect(s, 0)),
    ("connection", |s| inspect(s, 1)),
    ("services", services),
    ("settings", |s| {
        projects(s);
        s.navigate(Page::Settings);
    }),
    ("empty", |s| s.lang = Language::Korean),
];

fn projects(s: &mut State) {
    s.lang = Language::Korean;
    s.services.receive("services/list",json!({"docker":true,"instances":[{"id":"rc","kind":"redis","name":"redis-cache","version":"7-alpine","status":"running","port":6379,"internal_port":6379,"auth":true}]}));
    let mut list = Vec::new();
    for (id, title, branch, framework, runtime, live) in [
        ("studio", "Studio", "main", "Next.js", "process", true),
        (
            "api",
            "Studio API",
            "feature/search",
            "Laravel",
            "compose",
            true,
        ),
        ("docs", "Documentation", "main", "Astro", "process", false),
        (
            "store",
            "Local data",
            "develop",
            "Supabase",
            "supabase",
            true,
        ),
        (
            "worker",
            "Queue worker",
            "feature/jobs",
            "FastAPI",
            "docker",
            false,
        ),
        ("gateway", "Gateway", "main", "Go", "process", false),
    ] {
        let deps: Vec<&str> = if id == "studio" { vec!["api"] } else { vec![] };
        let command = if runtime == "compose" {
            vec!["docker", "compose", "up", "-d"]
        } else {
            vec!["npm", "run", "dev"]
        };
        list.push(json!({"id":id,"name":title,"path":format!("~/Projects/{id}"),"framework":framework,
        "runtime":runtime,"branch":branch,"trusted":live,"running":live,"idle_effective":20,"seconds_left":if live{Some(1080)}else{None},"domain":format!("{id}.localhost"),
        "url":format!("https://{id}.localhost:47832/"),"command":command,"depends_on":deps,"dependency_ids":deps}));
    }
    s.update_snapshot(json!({"roots":[{"path":"~/Projects","depth":2},{"path":"~/Sandboxes","depth":1}],
        "projects":list,"tracking":{"status":"idle"},"events":[],"containers":[],"capture":false,"https":true}));
}

fn traffic(s: &mut State) {
    projects(s);
    s.navigate(Page::Traffic);
    s.traffic.pause();
    let mut snapshot = s.snapshot.clone();
    snapshot["tracking"] = json!({"status":"active"});
    snapshot["containers"] = json!([{"name":"api-server","id":"server","project":"api"},{"name":"studio-db","id":"db","project":"store"},{"name":"redis-cache","id":"cache","project":"redis-cache"}]);
    let mut events = Vec::new();
    for i in 0..44 {
        let id = 100 - i;
        let at = 1_780_047_021_000u64 - i * 1250;
        let e = match i % 6 {
            1 | 4 => {
                let (to, protocol, port, target) = if i % 6 == 1 {
                    ("db", "PostgreSQL", 5432, "studio-db")
                } else {
                    ("cache", "Redis", 6379, "redis-cache")
                };
                json!({"id":id,"at":at,"from":"server","to":to,"source_name":"api-server","target_name":target,"source_project":"api",
                    "target_project":if to=="db"{"store"}else{"redis-cache"},"source_port":51400+i,"port":port,"protocol":protocol,"state":"established","source_ip":"172.20.0.2","target_ip":"172.20.0.3","complete":true,"kind":"tcp","method":"TCP"})
            }
            n => {
                let (from, to, method, path, status) = match n {
                    0 => ("studio", "api", "GET", "/v1/projects", 200),
                    2 => ("Browser", "studio", "GET", "/dashboard", 200),
                    3 => ("studio", "api", "POST", "/v1/search", 201),
                    _ => ("studio", "api", "GET", "/v1/tasks/38", 404),
                };
                json!({"id":id,"at":at,"from":from,"to":to,"method":method,"path":path,"status":status,"complete":true,"duration_ms":11+i,"request_bytes":0,"response_bytes":1240+i*41})
            }
        };
        events.push(e);
    }
    snapshot["events"] = Value::Array(events);
    snapshot["capture"] = json!(true);
    s.update_snapshot(snapshot);
}

fn developer(s: &mut State) {
    traffic(s);
    s.usage.demo();
    let mut next = s.snapshot.clone();
    let projects = next["projects"].as_array_mut().unwrap();
    projects.truncate(2);
    for (site, name) in projects.iter_mut().zip(["Studio", "Studio API"]) {
        site["repository_path"] = json!("/Projects/Studio");
        site["checkout_path"] = json!("/Projects/Studio");
        site["path"] = json!(format!("/Projects/Studio/apps/{name}"));
        site["branch"] = json!("main");
    }
    for i in 0..2 {
        let mut other = projects[i].clone();
        other["id"] = json!(format!("{}-feature", projects[i]["id"].as_str().unwrap()));
        other["path"] = json!(format!(
            "/Projects/Studio-search/apps/{}",
            projects[i]["name"].as_str().unwrap()
        ));
        other["checkout_path"] = json!("/Projects/Studio-search");
        other["branch"] = json!("feature/search");
        other["running"] = json!(false);
        projects.push(other);
    }
    projects.push(json!({"id":"store","name":"PostgreSQL","runtime":"supabase","framework":"supabase","running":true,"path":"/Projects/Data","branch":"develop","repository_path":"/Projects/Data","checkout_path":"/Projects/Data"}));
    s.update_snapshot(next);
    s.select_node("api");
}

fn inspect(s: &mut State, index: usize) {
    traffic(s);
    let mut event = s.snapshot["events"][index].clone();
    let id = event["id"].as_u64().unwrap();
    if event["kind"] != "tcp" {
        event["http_version"] = json!("HTTP/1.1");
        event["wait_ms"] = json!(9);
        event["query"] = json!([["sort", "name"], ["limit", "25"]]);
        event["request_headers"] = json!([["Accept", "application/json"]]);
        event["response_headers"] = json!([["Content-Type", "application/json"]]);
        event["response_body"] = json!(
            json!({
                "items": [
                    {"id": 24, "name": "Studio", "active": true},
                    {"id": 38, "name": "Documentation", "active": false}
                ],
                "total": 2
            })
            .to_string()
        );
    }
    s.traffic.open(id);
    s.traffic.receive(id, event);
}

fn services(s: &mut State) {
    projects(s);
    s.navigate(Page::Services);
    let catalog:Vec<_>=[
        ("postgres","PostgreSQL","database",5432,"17"),("redis","Redis","cache",6379,"7-alpine"),
        ("mysql","MySQL","database",3306,"8.4"),("mariadb","MariaDB","database",3306,"11"),
        ("mongo","MongoDB","database",27017,"8"),("valkey","Valkey","cache",6379,"8"),
        ("memcached","Memcached","cache",11211,"1.6-alpine"),("rabbitmq","RabbitMQ","queue",5672,"4-management"),
        ("mailpit","Mailpit","mail",1025,"latest"),("clickhouse","ClickHouse","database",8123,"25.8"),
    ].into_iter().map(|(kind,title,category,port,version)|json!({"kind":kind,"title":title,"category":category,"image":kind,"port":port,"persistent":kind!="mailpit"&&kind!="memcached","versions":if kind=="postgres"{vec!["17","18","16"]}else{vec![version]}})).collect();
    s.services.receive("services/list",json!({"docker":true,"catalog":catalog,
        "instances":[
        {"id":"pg","kind":"postgres","name":"studio-db","version":"17","status":"running","port":5433,"internal_port":5432,"network":"branchquay-net-studio","volume":"branchquay-data-studio","auth":true,"database":"postgres","username":"postgres"},
        {"id":"rc","kind":"redis","name":"redis-cache","version":"7-alpine","status":"running","port":6379,"network":"branchquay-net-cache","volume":"branchquay-data-cache","auth":true,"internal_port":6379},
        {"id":"mail","kind":"mailpit","name":"preview-mail","version":"latest","status":"stopped","port":1025,"web_port":8025,"internal_port":1025,"auth":false}],
        "archived":[{"id":"archive","kind":"mysql","name":"test-mysql","version":"8.4","status":"archived"}]}));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    fn mount(scene: &str, w: f32, h: f32) -> Runtime<State> {
        let mut state = State::default();
        let (_, init) = SCENES.iter().find(|(name, _)| *name == scene).unwrap();
        init(&mut state);
        let mut rt = Runtime::new(
            state,
            view,
            (w, h),
            Env {
                system_dark: false,
                scale: 2.,
            },
        );
        rt.frame(0.);
        rt
    }
    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("Missing element {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
    }
    #[test]
    fn sidebar_scroll_moves_rows_without_moving_the_workspace() {
        for count in [16, 80] {
            let mut state = State::default();
            traffic(&mut state);
            let mut snapshot = state.snapshot.clone();
            snapshot["projects"] = Value::Array((0..count).map(|i| json!({"id":format!("p{i}"),"name":format!("Site {i:03}"),"branch":"main","runtime":"process","path":format!("/sample/{i}")})).collect());
            state.update_snapshot(snapshot);
            let mut rt = Runtime::new(
                state,
                view,
                (1080., 650.),
                Env {
                    system_dark: false,
                    scale: 2.,
                },
            );
            rt.frame(0.);
            let origin = rt.find("flow-graph").unwrap();
            let (x, y) = rt.find("project-p2").unwrap();
            rt.pointer_move(x, y);
            rt.frame(0.1);
            // A headless frame has no Metal renderer to consume pending icon uploads.
            let mut dirty = Vec::new();
            rt.images.take_dirty_pages(&mut dirty);
            for page in dirty {
                rt.images
                    .drain_page_uploads(page, false, |_, _, _, _, _| {});
            }
            let size = [2160, 1300];
            let base = rt
                .present_arm_pose_headless(size)
                .expect("sidebar layer should be reusable");
            let mut last = 0.;
            for i in 0..24 {
                let phase = if i == 0 {
                    rune::GesturePhase::Began
                } else {
                    rune::GesturePhase::Moved
                };
                rt.wheel_event(
                    rune::WheelEvent::new(0., -8.)
                        .at(x, y)
                        .phase(phase)
                        .precise(true)
                        .notch(false),
                );
                let frame = rt
                    .present_step_pose_headless(size)
                    .expect("scroll within the prepared rows");
                assert_eq!(base.content_key, frame.content_key);
                let offset = rt.scroll_offset_f64("project-list").unwrap().1;
                assert!(offset > last, "step {i} {offset} after {last}");
                last = offset;
            }
            assert_eq!(origin, rt.find("flow-graph").unwrap());
            assert!((last - 192.).abs() < 1.);
            click(&mut rt, "project-p8");
            assert_eq!(rt.state.traffic.node(), Some("p8"));
        }
    }

    #[test]
    fn project_tree_collapse_filter_and_reveal() {
        let mut rt = mount("projects", 1280., 820.);
        rt.update(|s, tx| {
            tx.instant();
            let mut snapshot = s.snapshot.clone();
            snapshot["projects"] = json!([
                {"id":"web", "name":"web", "branch":"main", "path":"/repo/web", "repository_path":"/repo", "checkout_path":"/repo", "running":true},
                {"id":"api", "name":"api", "branch":"main", "path":"/repo/api", "repository_path":"/repo", "checkout_path":"/repo", "running":false}
            ]);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.05);
        assert!(rt.find("project-web").is_some());
        click(&mut rt, "group-checkout:/repo");
        assert!(rt.find("project-web").is_none());
        rt.update(|s, tx| {
            tx.instant();
            s.reveal("web");
        });
        rt.frame(0.05);
        assert!(rt.find("project-web").is_some());
        click(&mut rt, "filter-running");
        assert!(rt.find("project-web").is_some());
        assert!(rt.find("project-api").is_none());
        rt.update(|s, tx| {
            tx.instant();
            s.reveal("api");
        });
        rt.frame(0.05);
        assert!(rt.find("project-api").is_some());
    }

    #[test]
    fn focused_palette_opens_the_visible_keyboard_selection() {
        let mut rt = mount("traffic", 1280., 820.);
        click(&mut rt, "open-palette");
        for key in [Key::Down, Key::Enter] {
            rt.key(KeyEvent {
                key,
                mods: rune::Mods::NONE,
            });
            rt.frame(0.04);
        }
        assert_eq!(rt.state.page, Page::Traffic);
        assert_eq!(rt.state.traffic.node(), Some("api"));
    }

    #[test]
    fn editing_palette_query_returns_to_first_match_but_caret_motion_does_not() {
        for (edit, expected) in [(Key::Text("studio".into()), "studio"), (Key::Left, "api")] {
            let mut rt = mount("traffic", 1280., 820.);
            click(&mut rt, "open-palette");
            for key in [Key::Down, edit, Key::Enter] {
                rt.key(KeyEvent {
                    key,
                    mods: rune::Mods::NONE,
                });
                rt.frame(0.04);
            }
            assert_eq!(rt.state.traffic.node(), Some(expected));
        }
    }

    #[test]
    fn korean_command_keys_open_search_without_changing_regular_input() {
        let mut rt = mount("traffic", 1240., 800.);
        rt.update(|s, tx| {
            let physical = Some(rune::PhysicalKeyCode::KeyK);
            let mut key = KeyEvent {
                key: Key::Text("ㅏ".into()),
                mods: Default::default(),
            };
            tx.with_physical_key(physical, |tx| {
                assert!(!on_key(s, &key, tx));
                key.mods.cmd = true;
                key.key = Key::Command('ㅏ');
                assert!(on_key(s, &key, tx));
            });
        });
        rt.frame(0.03);
        assert!(rt.find("palette-input").is_some());
        rt.update(|s, tx| {
            let key = KeyEvent {
                key: Key::Command('ㅏ'),
                mods: rune::Mods {
                    cmd: true,
                    ..Default::default()
                },
            };
            tx.with_physical_key(Some(rune::PhysicalKeyCode::KeyK), |tx| {
                assert!(on_key(s, &key, tx));
            });
        });
        rt.frame(0.03);
        assert!(rt.find("palette-input").is_some());
    }

    #[test]
    fn switch_between_native_views() {
        let mut rt = mount("projects", 1240., 800.);
        click(&mut rt, "project-studio");
        assert_eq!(rt.state.traffic.node(), Some("studio"));
        assert!(rt.find("flow-graph").is_some());
        assert!(rt.find("project-inspector").is_some());
        click(&mut rt, "open-log");
        assert_eq!(rt.state.projects.log_id(), Some("studio"));
        click(&mut rt, "close-log");
        click(&mut rt, "nav-settings");
        assert_eq!(rt.state.page, Page::Settings);
        click(&mut rt, "settings-appearance");
        click(&mut rt, "lang-en");
        assert_eq!(rt.state.lang, Language::English);
        click(&mut rt, "close-settings");
        click(&mut rt, "nav-services");
        assert_eq!(rt.state.page, Page::Services);
        assert!(rt.state.projects.log_id().is_none());
        click(&mut rt, "close-services");
        assert!(rt.find("flow-graph").is_some());
    }
    #[test]
    fn selected_detail_survives_rollover_but_not_clear_from_another_client() {
        let mut rt = mount("request", 1280., 820.);
        rt.update(|s, _| {
            let mut next = s.snapshot.clone();
            next["events"] = json!([{"id":120,"from":"Browser","to":"studio","status":200}]);
            s.update_snapshot(next);
        });
        rt.frame(0.05);
        assert!(rt.find("retained-detail").is_some());
        assert!(rt.state.traffic.has_request());
        rt.update(|s, _| {
            let mut next = s.snapshot.clone();
            next["history_epoch"] = json!(1);
            next["events"][0]["id"] = json!(121);
            s.update_snapshot(next);
        });
        rt.frame(0.05);
        assert!(!rt.state.traffic.has_request());
        assert!(rt.find("retained-detail").is_none());
    }

    #[test]
    fn consecutive_requests_do_not_interrupt_the_previous_marker() {
        let mut rt = mount("traffic", 1240., 800.);
        for id in [101, 102] {
            rt.update(|s, tx| {
                tx.instant();
                let mut snapshot = s.snapshot.clone();
                let mut next = snapshot["events"][0].clone();
                next["id"] = json!(id);
                snapshot["events"].as_array_mut().unwrap().insert(0, next);
                s.update_snapshot(snapshot);
            });
            rt.frame(0.02);
        }
        assert!(rt.find("flow-101").is_some());
        assert!(rt.find("flow-102").is_some());
    }

    #[test]
    fn visible_traffic_while_using_another_app() {
        let mut rt = mount("traffic", 1240., 800.);
        rt.update(|s, tx| {
            tx.instant();
            s.blurred = true;
            s.activity();
            let mut snapshot = s.snapshot.clone();
            snapshot["events"][0]["id"] = json!(101);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.01);
        let start = rt
            .find("flow-101")
            .expect("live request while browser has focus");
        for _ in 0..12 {
            rt.frame(0.02);
        }
        let mid = rt.find("flow-101").unwrap();
        assert!(mid.0 > start.0 + 8., "marker should travel along the route");
        rt.update(|s, tx| {
            tx.instant();
            s.hidden = true;
            s.activity();
        });
        rt.frame(0.01);
        assert!(rt.find("flow-101").is_none());
    }

    #[test]
    fn graph_moves_for_a_new_request_then_rests_until_the_next_one() {
        let mut rt = mount("traffic", 1240., 800.);
        assert!(rt.find("flow-100").is_none());
        rt.update(|s, tx| {
            tx.instant();
            let mut snapshot = s.snapshot.clone();
            snapshot["events"][0]["id"] = json!(101);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.01);
        assert!(rt.find("flow-101").is_some());
        assert!(rt.animating());
        for _ in 0..60 {
            rt.frame(0.02);
        }
        assert!(!rt.animating());
        rt.update(|s, tx| {
            tx.instant();
            s.hidden = true;
            s.activity();
        });
        rt.frame(0.01);
        assert!(rt.find("flow-101").is_none());
        rt.update(|s, tx| {
            tx.instant();
            s.hidden = false;
            s.activity();
            let mut snapshot = s.snapshot.clone();
            snapshot["events"][0]["id"] = json!(160);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.01);
        assert!(rt.find("flow-160").is_none());
        assert!(!rt.animating());
        rt.update(|s, tx| {
            tx.instant();
            s.navigate(Page::Services);
            s.navigate(Page::Traffic);
            let mut snapshot = s.snapshot.clone();
            snapshot["events"][0]["id"] = json!(200);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.01);
        assert!(rt.find("flow-200").is_none());
        assert!(!rt.animating());
    }

    #[test]
    fn removing_a_folder_keeps_remaining_sites_visible() {
        let mut rt = mount("projects", 1280., 820.);
        assert!(rt.find("folder-scopes").is_none());
        assert!(rt.find("project-studio").is_some());
        rt.update(|s, tx| {
            tx.instant();
            let mut snapshot = s.snapshot.clone();
            snapshot["roots"].as_array_mut().unwrap().pop();
            s.update_snapshot(snapshot);
        });
        rt.frame(0.05);
        assert!(rt.find("folder-scopes").is_none());
        assert!(rt.find("project-studio").is_some());
    }

    #[test]
    fn clicking_a_route_twice_at_the_same_position_clears_its_filter() {
        let mut rt = mount("traffic", 1280., 820.);
        let (x, y) = rt.find("edge-studio-api").unwrap();
        for selected in [true, false] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
            assert_eq!(rt.state.traffic.has_selection(), selected);
        }
    }

    #[test]
    fn selecting_a_site_exposes_only_the_related_route_labels() {
        let mut rt = mount("traffic", 1280., 820.);
        assert!(rt.find("edge-label-studio-api").is_none());
        click(&mut rt, "project-studio");
        assert!(rt.find("edge-label-studio-api").is_some());
        assert!(rt.find("edge-label-api-store").is_none());
        click(&mut rt, "edge-studio-api");
        assert!(rt.find("request-100").is_some());
        assert!(rt.find("request-98").is_none());
        click(&mut rt, "edge-studio-api");
        assert!(rt.find("request-98").is_some());
    }

    #[test]
    fn compact_rows_keep_both_the_site_and_branch_visible() {
        let mut rt = mount("traffic", 1280., 820.);
        let distance = |rt: &mut Runtime<State>, first: &str, second: &str| {
            rt.find(second).unwrap().1 - rt.find(first).unwrap().1
        };
        let site_spacing = distance(&mut rt, "project-studio", "project-api");
        let request_spacing = distance(&mut rt, "request-100", "request-99");
        click(&mut rt, "nav-settings");
        click(&mut rt, "settings-appearance");
        click(&mut rt, "appearance-dense");
        click(&mut rt, "close-settings");
        assert!(rt.state.layout.dense);
        assert!(distance(&mut rt, "project-studio", "project-api") < site_spacing);
        assert!(distance(&mut rt, "request-100", "request-99") < request_spacing);
        click(&mut rt, "project-api");
        assert_eq!(rt.state.traffic.node(), Some("api"));
        assert!(rt.find("request-99").is_some());
    }

    #[test]
    fn jump_reveals_an_offscreen_node_and_minimap_can_pan_away() {
        let mut rt = mount("traffic", 1180., 780.);
        for _ in 0..4 {
            click(&mut rt, "flow-zoom-in");
        }
        assert!(rt.find("node-store").is_none());
        click(&mut rt, "open-palette");
        click(&mut rt, "palette-store");
        assert!(rt.find("node-store").is_some());
        assert!(rt.find("project-inspector").is_some());
        let (x, y) = rt.find("flow-viewport").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(x - 25., y);
        rt.frame(0.05);
        rt.pointer_move(x - 55., y);
        rt.pointer_up(x - 55., y);
        rt.frame(0.05);
        assert!(rt.find("node-store").is_none());
        assert!(rt.find("node-Browser").is_some());
        click(&mut rt, "flow-fit");
        assert!(rt.find("node-store").is_some());
        assert!(rt.find("flow-overview").is_none());
    }

    #[test]
    fn sidebar_graph_and_lower_inspector_follow_one_selection() {
        let mut rt = mount("traffic", 1280., 820.);
        for key in [
            "sidebar",
            "flow-graph",
            "requests",
            "project-studio",
            "nav-settings",
            "open-palette",
        ] {
            assert!(rt.find(key).is_some(), "{key}");
        }
        click(&mut rt, "project-studio");
        assert!(rt.find("node-studio").is_some());
        assert!(rt.find("request-99").is_none());
        click(&mut rt, "request-100");
        assert!(rt.find("inspector").is_some());
        click(&mut rt, "close-inspector");
        assert!(rt.find("project-inspector").is_some());
        click(&mut rt, "open-palette");
        click(&mut rt, "palette-api");
        assert_eq!(rt.state.traffic.node(), Some("api"));
        click(&mut rt, "toggle-sidebar");
        assert!(rt.state.layout.collapsed);
        click(&mut rt, "toggle-sidebar");
        assert!(!rt.state.layout.collapsed);
    }
    #[test]
    fn setup_panels_are_reachable_without_leaving_the_workspace() {
        let mut rt = mount("traffic", 960., 670.);
        click(&mut rt, "project-api");
        click(&mut rt, "nav-settings");
        click(&mut rt, "settings-status");
        assert!(rt.find("check-git").is_some());
        assert!(rt.find("check-supabase").is_some());
        click(&mut rt, "settings-mcp");
        assert!(rt.find("copy-mcp").is_some());
        click(&mut rt, "settings-services");
        click(&mut rt, "open-services");
        assert_eq!(rt.state.page, Page::Services);
        click(&mut rt, "close-services");
        assert_eq!(rt.state.traffic.node(), Some("api"));
        assert!(rt.find("project-inspector").is_some());
    }
    #[test]
    fn service_catalog_and_configuration_are_reachable() {
        let mut rt = mount("services", 1240., 800.);
        click(&mut rt, "service-add");
        click(&mut rt, "catalog-postgres");
        click(&mut rt, "version-18");
        assert!(rt.find("service-name").is_some());
        click(&mut rt, "service-back");
        assert!(rt.find("catalog-redis").is_some());
    }
    #[test]
    fn route_filters_and_inspector_open_real_elements() {
        let mut rt = mount("traffic", 1240., 800.);
        click(&mut rt, "request-100");
        assert_eq!(rt.state.traffic.requested(), Some(100));
        rt.state.traffic.receive(
            100,
            json!({"id":100,"to":"api","path":"/v1/projects","method":"GET","complete":true}),
        );
        rt.update(|_, _| {});
        rt.frame(0.1);
        click(&mut rt, "inspector-tab-4");
        click(&mut rt, "close-inspector");
        click(&mut rt, "traffic-filter-2");
        assert!(rt.find("request-100").is_none());
        assert!(rt.find("request-99").is_some());
        click(&mut rt, "request-99");
        assert_eq!(rt.state.traffic.requested(), Some(99));
    }

    #[test]
    fn credentials_are_discarded_on_navigation_and_removal_needs_confirmation() {
        let mut rt = mount("services", 1240., 800.);
        click(&mut rt, "service-pg");
        click(&mut rt, "show-credentials");
        rt.update(|s, _| {
            s.completed(
                "services/credentials",
                Ok(json!({"username":"reader","database":"catalog"})),
            )
        });
        rt.frame(0.05);
        assert!(rt.find("copy-username").is_some());
        click(&mut rt, "close-services");
        click(&mut rt, "nav-services");
        click(&mut rt, "service-pg");
        assert!(rt.find("copy-username").is_none());
        assert!(rt.find("service-confirm-remove").is_none());
        click(&mut rt, "service-remove");
        assert!(rt.find("service-confirm-remove").is_some());
    }
    #[test]
    fn runtime_selector_is_available_only_while_project_is_stopped() {
        let mut rt = mount("idle", 1280., 960.);
        rt.update(|s, _| {
            let mut snapshot = s.snapshot.clone();
            let site = snapshot["projects"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|p| p["id"] == "studio")
                .unwrap();
            site["runtime_options"] = json!(["process", "docker-php"]);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.1);
        assert!(rt.find("site-runtime").is_some());
        rt.update(|s, _| {
            let mut snapshot = s.snapshot.clone();
            let site = snapshot["projects"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|p| p["id"] == "studio")
                .unwrap();
            site["starting"] = json!(true);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.2);
        assert!(rt.find("site-runtime").is_none());
        assert!(rt.find("project-action").is_none());
    }

    #[test]
    fn engine_controls_follow_connection_and_configuration_capabilities() {
        let mut rt = mount("settings", 1280., 960.);
        rt.update(|s, _| {
            s.settings = crate::settings::Tab::Services;
            s.services.receive("services/list", json!({
                "docker":false, "instances":[], "engine":{
                    "name":"Colima", "automatic":false, "can_start":true, "can_configure":true,
                    "presets":[{"cpu":2,"memory":4}], "options":[{"id":"colima","name":"Colima"}]
                }
            }));
        });
        rt.frame(0.1);
        assert!(rt.find("engine-select").is_some());
        assert!(rt.find("engine-start").is_some());
        assert!(rt.find("engine-start-2-4").is_some());
        assert!(rt.find("engine-start-4-8").is_none());
        assert!(rt.find("engine-start-8-16").is_none());
        assert!(rt.find("engine-refresh").is_some());
        rt.update(|s, _| s.services.receive("services/list", json!({"docker":true,"instances":[],"engine":{"name":"Colima","can_start":true,"can_configure":true,"options":[]}})));
        rt.frame(0.2);
        assert!(rt.find("engine-start").is_none());
        assert!(rt.find("engine-start-2-4").is_none());
    }

    #[test]
    fn site_links_reveal_the_dependency_without_starting_either_checkout() {
        let mut rt = mount("idle", 1280., 960.);
        click(&mut rt, "dependency-api");
        assert_eq!(rt.state.traffic.node(), Some("api"));
        assert!(
            crate::projects::sites(&rt.state)
                .iter()
                .all(|site| site["running"] == false && site["trusted"] == false)
        );
        click(&mut rt, "project-action");
        assert_eq!(rt.state.review.as_deref(), Some("api"));
    }

    #[test]
    fn log_filter_and_dependency_selection_are_reversible() {
        let mut rt = mount("traffic", 1240., 800.);
        click(&mut rt, "node-store");
        assert!(rt.find("request-100").is_none());
        assert!(rt.find("request-99").is_some());
        click(&mut rt, "reset-target");
        assert!(rt.find("request-100").is_some());
        click(&mut rt, "edge-studio-api");
        assert!(rt.find("request-99").is_none());
    }
    #[test]
    fn large_project_lists_keep_only_a_window_of_rows_mounted() {
        let mut s = State::default();
        let data:Vec<_>=(0..2000).map(|i|json!({"id":i.to_string(),"name":format!("App {i}"),"path":format!("/demo/{i}")})).collect();
        s.update_snapshot(json!({"projects":data}));
        let mut rt = Runtime::new(
            s,
            view,
            (1040., 650.),
            Env {
                system_dark: false,
                scale: 1.,
            },
        );
        rt.frame(0.);
        assert!(rt.find("project-0").is_some());
        assert!(rt.find("project-1999").is_none());
        rt.update(|s, _| s.projects.find("App 1999"));
        rt.frame(0.05);
        assert!(rt.find("project-1999").is_some());
    }
    #[test]
    fn resource_interval_and_request_controls_remain_reachable() {
        let mut rt = mount("traffic", 1280., 820.);
        click(&mut rt, "open-usage");
        assert_eq!(rt.state.page, Page::Usage);
        click(&mut rt, "usage-range-2");
        click(&mut rt, "close-usage");
        click(&mut rt, "toggle-search");
        assert!(rt.find("traffic-search").is_some());
        click(&mut rt, "traffic-filter-4");
        assert!(rt.find("request-95").is_some());
        assert!(rt.find("request-100").is_none());
        click(&mut rt, "history-maximize");
        assert!(rt.find("flow-graph").is_none());
        click(&mut rt, "history-maximize");
        assert!(rt.find("flow-graph").is_some());
        assert!(rt.find("request-95").is_some());
    }

    #[test]
    fn client_and_one_site_share_the_center_without_empty_lanes() {
        let mut rt = mount("single", 1250., 760.);
        rt.update(|s, tx| {
            tx.instant();
            let mut snapshot = s.snapshot.clone();
            snapshot["events"] =
                json!([{"id":1,"from":"Browser","to":"studio","method":"GET","path":"/"}]);
            s.update_snapshot(snapshot);
        });
        rt.frame(0.02);
        let center = rt.find("flow-graph").unwrap().0;
        let client = rt.find("node-Browser").unwrap().0;
        let site = rt.find("node-studio").unwrap().0;
        assert!((center - (client + site) / 2.).abs() < 1.);
        assert!(client < site);
        assert!(rt.find("lane-2").is_none() && rt.find("lane-3").is_none());
        assert!(rt.find("flow-single-actions").is_none());
    }

    #[test]
    fn traffic_updates_during_a_flight_do_not_restart_the_animation() {
        let mut rt = mount("traffic", 1280., 820.);
        let start = std::time::Instant::now();
        let mut positions = vec![];
        for id in 101..=112 {
            rt.update(|s, tx| {
                tx.instant();
                s.traffic.frame_time = Some(start + Duration::from_secs_f64(tx.clock()));
                let mut next = s.snapshot.clone();
                let mut event = next["events"][0].clone();
                event["id"] = json!(id);
                next["events"].as_array_mut().unwrap().insert(0, event);
                s.update_snapshot(next);
            });
            rt.frame(0.05);
            positions.push(rt.find("flow-dot-101").unwrap().0);
        }
        assert!(
            positions.windows(2).all(|pair| pair[1] > pair[0]),
            "{positions:?}"
        );
        assert!(positions[11] - positions[0] > 60.);
        rt.frame(0.2);
        rt.update(|s, tx| {
            tx.instant();
            s.traffic.frame_time = Some(start + Duration::from_secs_f64(tx.clock()));
            s.update_snapshot(s.snapshot.clone());
        });
        rt.frame(0.01);
        assert!(rt.find("flow-dot-101").is_none());
    }

    #[test]
    fn single_site_actions_are_centered_under_the_node() {
        for (w, h) in [(820., 590.), (1440., 900.)] {
            let rt = mount("single", w, h);
            let (x, y) = rt.find("node-studio").unwrap();
            let (ax, ay) = rt.find("flow-single-actions").unwrap();
            assert!((ax - x).abs() < 1., "node {x}, actions {ax}");
            assert!(ay - y > 44.);
            assert!(rt.find("flow-zoom-out").unwrap().1 - ay >= CONTROL_HEIGHT);
        }
    }

    #[test]
    fn zoom_label_and_buttons_share_the_same_center_at_all_scales() {
        for w in [820., 1430.] {
            let mut rt = mount("traffic", w, 740.);
            let mut left = None;
            for key in ["flow-actual", "flow-zoom-out", "flow-zoom-in", "flow-fit"] {
                click(&mut rt, key);
                let (x, center) = rt.find("flow-zoom-percent").unwrap();
                let (minus, y) = rt.find("flow-zoom-out").unwrap();
                let (plus, z) = rt.find("flow-zoom-in").unwrap();
                assert!(
                    (center - y).abs() < 1. && (center - z).abs() < 1.,
                    "button {y} and label {center}"
                );
                assert!((x - (minus + plus) / 2.).abs() < 1.);
                assert_eq!(*left.get_or_insert(plus), plus);
            }
        }
    }

    #[test]
    fn switching_workspaces_keeps_selection_and_request_filters() {
        let mut rt = mount("traffic", 1250., 800.);
        click(&mut rt, "project-api");
        click(&mut rt, "traffic-filter-4");
        click(&mut rt, "view-requests");
        assert!(rt.find("flow-graph").is_none());
        assert!(rt.find("request-95").is_some());
        click(&mut rt, "view-logs");
        assert_eq!(rt.state.projects.log_id(), Some("api"));
        assert!(rt.find("log-text").is_some());
        click(&mut rt, "view-traffic");
        assert_eq!(rt.state.traffic.node(), Some("api"));
        assert!(rt.find("flow-graph").is_some());
        assert!(rt.find("request-100").is_none());
        assert!(rt.find("request-95").is_some());
    }

    #[test]
    fn favorites_and_live_filters_keep_the_project_tree() {
        let mut rt = mount("developer", 1280., 820.);
        click(&mut rt, "favorite-api");
        click(&mut rt, "filter-favorites");
        assert!(rt.find("project-api").is_some());
        assert!(rt.find("project-studio").is_none());
        assert!(rt.find("group-repo:/Projects/Studio").is_some());
        click(&mut rt, "filter-running");
        assert!(rt.find("project-studio").is_some());
        assert!(rt.find("project-studio-feature").is_none());
        click(&mut rt, "filter-all");
        assert!(rt.find("project-studio-feature").is_some());
    }

    #[test]
    fn pausing_freezes_only_the_display_until_the_next_snapshot() {
        let mut rt = mount("traffic", 1280., 820.);
        click(&mut rt, "toggle-feed");
        for expected in [100, 125] {
            rt.update(|s, _| {
                let mut next = s.snapshot.clone();
                next["events"][0]["id"] = json!(125);
                s.update_snapshot(next);
            });
            rt.frame(0.02);
            assert_eq!(rt.state.snapshot["events"][0]["id"], expected);
            assert!(rt.find("flow-125").is_none());
            if expected == 100 {
                click(&mut rt, "toggle-feed");
            }
        }
    }

    #[test]
    fn a_paused_tcp_connection_retains_its_endpoints_when_evicted() {
        let mut rt = mount("traffic", 1280., 820.);
        click(&mut rt, "toggle-feed");
        let mut next = rt.state.snapshot.clone();
        next["events"] = json!([]);
        rt.update(|s, _| s.update_snapshot(next.clone()));
        rt.frame(0.01);
        click(&mut rt, "request-99");
        rt.update(|s, _| s.update_snapshot(next));
        rt.frame(0.02);
        assert!(rt.find("inspect-99-Overview").is_some());
        assert!(rt.find("retained-detail").is_some());
        assert!(rt.find("copy-curl").is_none());
        assert!(rt.state.traffic.requested().is_none());
    }

    #[test]
    fn a_new_request_arriving_during_a_click_does_not_replace_the_target() {
        let mut rt = mount("traffic", 1280., 820.);
        let (x, y) = rt.find("request-100").unwrap();
        rt.pointer_down(x, y);
        rt.frame(0.01);
        let mut next = rt.state.snapshot.clone();
        let mut row = next["events"][0].clone();
        row["id"] = json!(101);
        next["events"].as_array_mut().unwrap().insert(0, row);
        rt.update(|s, tx| {
            tx.instant();
            s.update_snapshot(next.clone());
        });
        rt.frame(0.05);
        rt.pointer_up(x, y);
        rt.frame(0.01);
        assert_eq!(rt.state.traffic.requested(), Some(100));
        rt.update(|s, tx| {
            tx.instant();
            s.update_snapshot(next);
        });
        rt.frame(0.05);
        assert!(rt.find("request-101").unwrap().1 < rt.find("request-100").unwrap().1);
    }

    #[test]
    fn focusing_request_search_does_not_hide_older_matching_records() {
        let mut rt = mount("traffic", 1280., 820.);
        rt.update(|s, tx| {
            s.layout.row_count = 3;
            s.traffic.expand(true);
            s.search_requests();
            s.finish_action(tx);
        });
        rt.frame(0.03);
        rt.key(KeyEvent {
            key: Key::Text("v1".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.01);
        click(&mut rt, "load-older");
        assert!(rt.find("request-94").is_some());
        click(&mut rt, "traffic-search");
        rt.key(KeyEvent {
            key: Key::Left,
            mods: rune::Mods::NONE,
        });
        rt.frame(0.04);
        assert!(rt.find("request-94").is_some());
        for key in [Key::Right, Key::Text("/".into())] {
            rt.key(KeyEvent {
                key,
                mods: rune::Mods::NONE,
            });
            rt.frame(0.03);
        }
        assert!(rt.find("request-100").is_some());
        assert!(rt.find("request-94").is_none());
    }

    #[test]
    fn arrow_keys_reach_older_requests_past_the_initial_window() {
        let mut rt = mount("traffic", 1280., 820.);
        click(&mut rt, "request-100");
        for id in (67..=100).rev() {
            rt.update(|s, tx| {
                assert_eq!(tx.focused(), Some(format!("request-{id}").as_str()));
                let key = if id == 67 { Key::Enter } else { Key::Down };
                assert!(on_key(
                    s,
                    &KeyEvent {
                        key,
                        mods: rune::Mods::NONE
                    },
                    tx
                ));
            });
            rt.frame(0.05);
        }
        assert_eq!(rt.state.traffic.requested(), Some(67));
        assert!(rt.scroll_offset_f64("request-list").unwrap().1 > 0.);
    }

    #[test]
    fn large_request_lists_mount_only_the_visible_window_and_keep_the_latest_first() {
        let mut rt = mount("traffic", 1280., 820.);
        rt.update(|s,tx|{
            tx.instant();
            s.layout.row_count = 300;
            s.layout.motion=false;
            let events = (1..=300).rev().map(|id|json!({"id":id,"from":"Browser","to":"studio","method":"GET","path":format!("/items/{id}"),"status":200,"complete":true})).collect::<Vec<_>>();
            let mut next=s.snapshot.clone();
            next["events"]=json!(events);
            s.update_snapshot(next);
        });
        rt.frame(0.02);
        assert!(rt.find("request-300").unwrap().1 < rt.find("request-299").unwrap().1);
        assert!(rt.find("request-1").is_none());
        let (x, y) = rt.find("request-299").unwrap();
        rt.wheel_event(
            rune::WheelEvent::new(0., -440.)
                .at(x, y)
                .precise(true)
                .notch(false),
        );
        rt.frame(0.05);
        assert!(rt.scroll_offset_f64("request-list").unwrap().1 > 0.);
        click(&mut rt, "request-288");
        assert_eq!(rt.state.traffic.requested(), Some(288));
        let position = rt.scroll_offset_f64("request-list").unwrap();
        rt.update(|s, tx| {
            tx.instant();
            let mut next = s.snapshot.clone();
            let events = next["events"].as_array_mut().unwrap();
            events.rotate_right(1);
            events[0]["id"] = json!(301);
            s.update_snapshot(next);
        });
        rt.frame(0.05);
        assert_eq!(rt.state.traffic.requested(), Some(288));
        assert_eq!(rt.scroll_offset_f64("request-list").unwrap(), position);
        assert!(rt.find("request-288").is_some());
    }
}

use super::*;
use source::Proposal;
mod wire;

#[derive(Default)]
pub(super) struct Session {
    connection: Option<wire::Transport>,
    pending: Job<Proposal>,
    state: &'static str,
    error: String,
}

impl Session {
    pub fn enabled(&self) -> bool {
        self.connection.is_some()
    }
    pub fn frame(&mut self, app: &mut App, ctx: &egui::Context) {
        if let Err(e) = self.pending.try_finish() {
            self.state = "failed";
            self.error = format!("{e:#}");
            app.status = self.error.clone();
        }
        if self.state == "checking" && self.pending.value.is_some() {
            self.state = "pending";
            app.status = key("dev.pending");
        }
        let Some(connection) = &self.connection else {
            return;
        };
        match connection.next() {
            Err(e) => {
                self.connection = None;
                self.error = e.to_string();
            }
            Ok(None) => {}
            Ok(Some(call)) => {
                let result = self
                    .handle(app, ctx, &call.request)
                    .unwrap_or_else(|e| json!({"ok":false,"error":format!("{e:#}")}));
                let submitted = call.request["method"] == "propose" && result["ok"] == true;
                if call.reply.send(result).is_err() && submitted {
                    // The transport timed out before acknowledging this request.
                    // Never keep it as a proposal that the client did not submit successfully.
                    self.pending = Job::default();
                    self.state = "rejected";
                }
            }
        }
    }
    fn handle(&mut self, app: &mut App, ctx: &egui::Context, v: &Value) -> Result<Value> {
        ensure!(self.enabled(), "接口已停用");
        let method = v["method"].as_str().context("请指定 method")?;
        for name in v.as_object().context("请求格式无效")?.keys() {
            ensure!(
                name == "method"
                    || (method == "propose" && matches!(name.as_str(), "revision" | "edits")),
                "不支持字段 {name}"
            );
        }
        app.track();
        let rev = app.document_revision;
        let mut result = json!({"ok":true,"revision":rev});
        match method {
            "status" => {
                result["playtest"] = app.review.playtest_status();
                result["proposal"] = json!(self.state);
                if !self.error.is_empty() {
                    result["message"] = json!(self.error);
                }
                if let Some(p) = &self.pending.value {
                    result["proposal_revision"] = json!(p.revision);
                    result["change_count"] = json!(p.changes.len());
                }
            }
            "selection" | "preview" => {
                let s = app
                    .project
                    .stories
                    .get(&app.current)
                    .context("未选中章节")?;
                let n = s["nodes"].get(app.selected).context("未选中步骤")?;
                let id = n["id"].as_str().context("步骤没有编号")?;
                result["story"] = json!(app.current);
                result["id"] = json!(id);
                if method == "selection" {
                    result["node"] = n.clone();
                    let ids = app
                        .multiselect
                        .iter()
                        .filter_map(|&i| s["nodes"].get(i)?.get("id")?.as_str())
                        .collect::<Vec<_>>();
                    result["selected"] = if ids.is_empty() {
                        json!([id])
                    } else {
                        json!(ids)
                    };
                    result["has_drafts"] = json!(app.snapshot_has_drafts());
                } else {
                    // Respect the editor's incoming branch at a join, including
                    // a manual route selected in the stage or split view.
                    result["state"] = app.preview.state_versioned(s, id, rev).clone();
                    result["rendering_performed"] = json!(false);
                }
            }
            "propose" => {
                ensure!(
                    v["revision"].as_u64() == Some(rev),
                    "工程已变化，请重新读取 selection"
                );
                ensure!(
                    !self.pending.busy() && self.pending.value.is_none(),
                    "已有提议等待处理"
                );
                ensure!(!app.snapshot_has_drafts(), "请先完成表单编辑");
                let edits: Vec<devtools::Edit> = serde_json::from_value(v["edits"].clone())?;
                ensure!(
                    (1..=1000).contains(&edits.len()),
                    "本机提议支持 1 至 1000 项修改"
                );
                let snap = app.project_snapshot();
                self.pending.start(ctx, rev, move || {
                    let old = snap();
                    let updated = devtools::apply_edits(&old, &edits)?;
                    Proposal::build(rev, &old, updated)
                })?;
                self.state = "checking";
                self.error.clear();
                result["proposal"] = json!(self.state);
                result["applied"] = json!(false);
            }
            _ => anyhow::bail!("支持 selection、preview、status、propose"),
        }
        Ok(result)
    }
    pub fn show(&mut self, app: &mut App, ui: &mut egui::Ui) -> Result<()> {
        ui.label(key("dev.access"));
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if let Some(connection) = &self.connection {
            let stop = ui
                .horizontal_wrapped(|ui| {
                    ui.strong(format!(
                        "{}   127.0.0.1:{}",
                        key("dev.online"),
                        connection.port()
                    ));
                    if ui.button(key("dev.credentials")).clicked() {
                        ui.ctx().copy_text(connection.config());
                        app.status = key("dev.copied");
                    }
                    ui.button(key("dev.stop")).clicked()
                })
                .inner;
            if stop {
                *self = Self::default();
                return Ok(());
            }
            if self.pending.busy() {
                ui.spinner();
            } else if let Some(proposal) = &mut self.pending.value {
                ui.strong(key("dev.pending"));
                if ui.button(key("dev.reject")).clicked() {
                    self.pending.value = None;
                    self.state = "rejected";
                } else if proposal.show(app, ui)? {
                    self.pending.value = None;
                    self.state = "applied";
                }
            } else {
                ui.weak(key("dev.ready"));
            }
        } else if ui.add(chrome::primary(ui, key("dev.connect"))).clicked() {
            self.connection = Some(wire::Transport::start(ui.ctx())?);
            self.state = "idle";
            self.error.clear();
        }
        ui.separator();
        ui.label(key("dev.local_code"));
        ui.monospace("from lom_modkit import EditorSession\neditor = EditorSession(input())\nprint(editor.selection())\nprint(editor.preview())");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_preview_keeps_the_selected_incoming_route() {
        let ctx = egui::Context::default();
        let mut app = App::from_context(&ctx, None, None);
        let mut p = Project::new();
        let story = json!({"story_schema":2,"id":"main","start":"pick","nodes":[
            {"id":"pick","type":"choice","options":[{"text":"A","goto":"a"},{"text":"B","goto":"b"}]},
            {"id":"a","type":"scene","view":"library","goto":"join"},
            {"id":"b","type":"scene","view":"bamboo_villa_dusk","goto":"join"},
            {"id":"join","type":"say","mode":"narrative","text":"same line"},
            {"id":"finish","type":"end"}
        ]});
        p.stories.insert("main".into(), story.clone());
        app.install(p);
        app.current = "main".into();
        app.selected = 3;
        app.track();
        let rev = app.document_revision;
        let mut session = Session {
            connection: Some(wire::Transport::start(&ctx).unwrap()),
            ..Default::default()
        };
        for (to, expected) in [
            ("a", "library"),
            ("b", "bamboo_villa_dusk"),
            ("a", "library"),
        ] {
            app.preview.choose_route(&story, rev, "pick", Some(to));
            let reply = session
                .handle(&mut app, &ctx, &json!({"method":"preview"}))
                .unwrap();
            assert_eq!(reply["id"], "join");
            assert_eq!(reply["state"]["view"], expected);
            assert_eq!(reply["rendering_performed"], false);
            assert_eq!(app.document_revision, rev);
        }
    }
    #[test]
    #[ignore = "exercise a separately exported Python SDK with LOM_SDK_DIR"]
    fn python_client_can_propose_and_user_can_accept_then_undo() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let ctx = egui::Context::default();
        let mut app = App::from_context(&ctx, None, None);
        app.install(Project::new());
        app.current = "main".into();
        app.selected = 0;
        let original = app.story().clone();
        let mut session = Session {
            connection: Some(wire::Transport::start(&ctx).unwrap()),
            ..Default::default()
        };
        let script = r#"
from lom_modkit import EditorSession
import sys, time
client=EditorSession(sys.stdin.readline())
now=client.selection()
assert now['selected']==['say1'] and not now['has_drafts']
assert client.preview()['rendering_performed'] is False
assert client.status()['playtest']['active'] is False
result=client.propose([dict(story=now['story'],node=now['id'],path='/text',value='Python 来稿')],revision=now['revision'])
assert result['applied'] is False and result['proposal']=='checking'
for i in range(100):
    row=client.status()
    if row['proposal']!='checking':
        assert row['proposal']=='pending' and row['change_count']==1, row
        break
    time.sleep(0.01)
else:
    raise RuntimeError('proposal still pending')
assert client.selection()['node']==now['node']
"#;
        let mut child = Command::new("python")
            .args(["-B", "-X", "utf8", "-c", script])
            .current_dir(std::env::var_os("LOM_SDK_DIR").expect("export the SDK first"))
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            child.stdin.take().unwrap(),
            "{}",
            session.connection.as_ref().unwrap().config()
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            session.frame(&mut app, &ctx);
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("Python SDK did not finish");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.story(), &original);
        session
            .pending
            .value
            .as_mut()
            .unwrap()
            .accept(&mut app)
            .unwrap();
        assert_eq!(app.story()["nodes"][0]["text"], "Python 来稿");
        app.undo();
        assert_eq!(app.story(), &original);
    }
    #[test]
    fn local_client_cannot_write_directly_or_apply_after_form_edit() {
        let ctx = egui::Context::default();
        let mut app = App::from_context(&ctx, None, None);
        app.project = Project::new();
        app.current = "main".into();
        app.selected = 0;
        app.track();
        app.flush();
        let mut session = Session {
            connection: Some(wire::Transport::start(&ctx).unwrap()),
            ..Default::default()
        };
        let s = session
            .handle(&mut app, &ctx, &json!({"method":"selection"}))
            .unwrap();
        assert_eq!(s["id"], "say1");
        assert_eq!(
            session
                .handle(&mut app, &ctx, &json!({"method":"preview"}))
                .unwrap()["rendering_performed"],
            false
        );
        let invalid = json!({"method":"apply","revision":s["revision"]});
        assert!(session.handle(&mut app, &ctx, &invalid).is_err());
        let proposal = json!({"method":"propose","revision":s["revision"],"edits":[
            {"story":"main","node":"say1","path":"/text","value":"来自脚本"}
        ]});
        assert_eq!(
            session.handle(&mut app, &ctx, &proposal).unwrap()["applied"],
            false
        );
        assert!(session.handle(&mut app, &ctx, &proposal).is_err());
        let deadline = Instant::now() + Duration::from_secs(10);
        while session.pending.busy() {
            session.frame(&mut app, &ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(session.state, "pending", "{}", session.error);
        assert_eq!(app.story()["nodes"][0], s["node"]);
        app.project.stories.get_mut("main").unwrap()["nodes"][0]["text"] = json!("保留我");
        assert!(session
            .pending
            .value
            .as_mut()
            .unwrap()
            .accept(&mut app)
            .is_err());
        assert_eq!(app.story()["nodes"][0]["text"], "保留我");
        assert!(session.handle(&mut app, &ctx, &proposal).is_err());
    }
}

use super::*;
pub(crate) fn fixture() -> Project {
    let mut p = Project::new();
    p.stories.insert(
        "main".into(),
        json!({"id":"main","story_schema":2,"start":"intro","nodes":[
            {"id":"intro","type":"wait","seconds":82.6},
            {"id":"rain","type":"say","text":"山里起雾"},
            {"id":"reply","type":"say","text":"伞给你"},
            {"id":"end","type":"end"}
        ]}),
    );
    p
}
fn job(p: &Project) -> Prepared {
    prepare(p, "main", "", Settings::default()).unwrap()
}
fn marker(id: &str, kind: &str, frame: u32) -> Value {
    json!({"story":"main","node":id,"kind":kind,"frame":frame})
}
fn observation(path: &Path, visits: &[Value], prefix: u32, frames: u32, cut: bool) -> PathBuf {
    let out = path.join("timeline.json");
    fs::write(
        &out,
        json!({"visits":visits,"frames":frames,"prefix":prefix,"cut":cut}).to_string(),
    )
    .unwrap();
    out
}
pub(crate) fn first(p: &Project, root: &Path) -> PathBuf {
    let path = root.join("story.mp4");
    let req = job(p);
    let plan = Plan::new(&req, root, &path).unwrap();
    let visits = [
        marker("intro", "wait", 0),
        marker("rain", "say", 2478),
        marker("reply", "say", 2553),
        marker("end", "end", 2607),
    ];
    let index = plan
        .complete(&req, &observation(root, &visits, 0, 2608, false), 2608)
        .unwrap();
    let movie = root.join("encoded");
    fs::write(&movie, b"test-movie").unwrap();
    plan.publish(index, &movie, &path, false).unwrap();
    assert!(!fs::read_to_string(sidecar(&path))
        .unwrap()
        .contains("山里起雾"));
    path
}
#[test]
fn locked_preset_falls_back_only_for_its_authored_slot_and_records_each_visit() {
    let root = tempfile::tempdir().unwrap();
    let mut project = fixture();
    let choice = json!({"id":"door","type":"choice","options":[
        {"text":"去山门","goto":"rain","conditions":[{"type":"stat_check","key":"lover","op":"==","value":9}]},
        {"text":"留下","goto":"reply"}
    ]});
    project.stories.get_mut("main").unwrap()["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(1, choice);
    let prepare = |slot: usize| {
        prepare_request(
            &project,
            &json!({
                "choices":{"main/door":slot}
            }),
        )
        .unwrap()
    };
    let req = prepare(0);
    let spec = specification(&req, Path::new("ffmpeg.exe"));
    assert_eq!(spec["conditional_choices"], json!(["main/door"]));
    assert!(specification(&prepare(1), Path::new("ffmpeg.exe"))
        .get("conditional_choices")
        .is_none());
    let path = root.path().join("door.mp4");
    let plan = Plan::new(&req, root.path(), &path).unwrap();
    let mut first = marker("door", "choice", 1);
    first["selected_option"] = json!(1);
    let mut second = marker("door", "choice", 51);
    second["selected_option"] = json!(0);
    let visits = [
        marker("intro", "wait", 0),
        first,
        marker("reply", "say", 25),
        second,
        marker("rain", "say", 70),
        marker("end", "end", 100),
    ];
    let index = plan
        .complete(&req, &observation(root.path(), &visits, 0, 101, false), 101)
        .unwrap();
    let source = root.path().join("test");
    fs::write(&source, b"sample").unwrap();
    let result = plan.publish(index, &source, &path, false).unwrap();
    let message = result["message"].as_str().unwrap();
    assert_eq!(message.matches("main/door").count(), 1);
    assert!(!message.contains('{'));
    let mut old = Document::open(&path).unwrap().index;
    assert_eq!(old.visits[1].selected_option, Some(1));
    assert_eq!(old.visits[3].selected_option, Some(0));
    assert_eq!(old.settings.choices["main/door"], 0);
    old.visits[1].selected_option = None;
    assert_eq!(
        old.completion_message(),
        crate::i18n::key("video.progress.complete")
    );
    old.visits[0].selected_option = Some(2);
    assert!(old.validate().is_err());
}

#[test]
fn seek_both_ways_note_roundtrip_and_same_frame_occurrences() {
    let root = tempfile::tempdir().unwrap();
    let path = first(&fixture(), root.path());
    let t = locate(&path, &json!({"seconds":83,"text":"改一下这里"}), true).unwrap();
    assert_eq!(t["frame"], 2490);
    assert_eq!(t["visit"]["node"], "rain");
    assert_eq!(t["notes"][0]["offset"], 12);
    assert_eq!(
        locate(&path, &json!({"script":"main","node":"rain"}), false).unwrap()["frame"],
        2478
    );
    let mut doc = Document::open(&path).unwrap();
    let mut stale = doc.clone();
    let note = doc.index.note(2490, "同一处的新想法").unwrap();
    doc.change_note(Some(0), Some(note)).unwrap();
    assert!(stale.change_note(Some(0), None).is_err());
    let mut doc = Document::open(&path).unwrap();
    assert_eq!(doc.index.notes[0].text, "同一处的新想法");
    doc.change_note(Some(0), None).unwrap();
    assert!(Document::open(&path).unwrap().index.notes.is_empty());
    let mut idx = doc.index;
    let mut twice = idx.visits[1].clone();
    twice.frame = 2553;
    twice.occurrence = 2;
    idx.visits.insert(3, twice);
    idx.validate().unwrap();
    assert_eq!(idx.visit_index("main", "rain", 2), Some(3));
    assert_eq!(idx.index_at(2553), 3);
    let note = idx.note(2564, "第二次").unwrap();
    idx.visits[3].frame += 10;
    assert_eq!(idx.note_frame(&note), Some(2574));
    idx.visits.remove(3);
    assert_eq!(idx.note_frame(&note), None);
}
#[test]
fn rejoin_only_after_new_speaker_has_replaced_the_old_line() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let mut p = fixture();
    let movie = first(&p, dir);
    locate(&movie, &json!({"frame":2554,"text":"下一句"}), true).unwrap();
    p.stories.get_mut("main").unwrap()["nodes"][1]["text"] = json!("山里落雨");
    let mut req = job(&p);
    req.reuse_from = Some(movie.clone());
    let plan = Plan::new(&req, dir, &dir.join("next.mp4")).unwrap();
    assert_eq!(
        plan.request().unwrap(),
        json!({"start":1,"return_visit":2,"return_frames":75,"return_location":"main/reply"})
    );
    let mut visits = [
        marker("intro", "wait", 0),
        marker("rain", "say", 2477),
        marker("reply", "say", 2552),
        marker("end", "end", 2618),
    ];
    assert!(plan
        .complete(&req, &observation(dir, &visits[..2], 2477, 75, true), 75)
        .is_err());
    let fixed = plan
        .complete(&req, &observation(dir, &visits[..3], 2477, 81, true), 81)
        .unwrap();
    assert_eq!(
        (fixed.frames, fixed.reused_prefix, fixed.reused_suffix),
        (2608, 2478, 49)
    );
    let original = Document::open(&movie).unwrap().index;
    assert_eq!(original.visits, fixed.visits);
    visits[2]["frame"] = json!(2563);
    let longer = plan
        .complete(&req, &observation(dir, &visits, 2477, 142, false), 142)
        .unwrap();
    assert_eq!(longer.reason, "duration");
    assert_eq!(longer.reused_suffix, 0);
    assert_eq!(longer.note_frame(&longer.notes[0]), Some(2565));
    assert_eq!(longer.matching_frame(&original, 2565, None), Some(2554));
    visits[0]["node"] = json!("end");
    assert!(plan
        .complete(&req, &observation(dir, &visits, 2477, 142, false), 142)
        .is_err());
}
#[test]
fn media_integrity_project_identity_and_retake_ranges() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let mut p = fixture();
    let old = first(&p, dir);
    let mut req = job(&p);
    req.reuse_from = Some(old.clone());
    let new = dir.join("next.mp4");
    assert!(Plan::new(&req, dir, &old).is_err());
    assert!(Plan::new(&req, dir, &new).unwrap().copy().is_some());
    let mode = |p: &Project| {
        let mut r = job(p);
        r.reuse_from = Some(old.clone());
        Plan::new(&r, dir, &new).unwrap().mode
    };
    p.stories.get_mut("main").unwrap()["nodes"][1]["_editor"]["note"] = json!("local");
    assert_eq!(mode(&p), Mode::Copy);
    p.stories.get_mut("main").unwrap()["nodes"][1]["voice"] = json!("user:test");
    assert_eq!(
        mode(&p),
        Mode::Retake {
            start: 1,
            until: None
        }
    );
    p.assets.insert("sound".into(), vec![42u8]);
    assert_eq!(mode(&p), Mode::Full("context"));
    req.original.manifest["id"] = json!("another_project");
    assert!(Plan::new(&req, dir, &new).is_err());
    let mut index = Document::open(&old).unwrap().index;
    index.previous = Some("../unexpected.mp4".into());
    assert!(index.validate().is_err());
    index.previous = None;
    index.visits[2].frame = 2;
    assert!(index.validate().is_err());
    fs::write(&old, b"substituted").unwrap();
    assert!(Document::open(&old).is_err());
}

#[test]
fn matching_playback_tracks_repeated_steps_at_different_rates_and_clamps_to_each_take() {
    let root = tempfile::tempdir().unwrap();
    let path = first(&fixture(), root.path());
    let mut current = Document::open(&path).unwrap().index;
    let mut other = current.clone();
    other.settings.fps = 60;
    other.frames *= 2;
    for v in &mut other.visits {
        v.frame *= 2;
    }
    assert_eq!(current.matching_frame(&other, 2490, None), Some(4980));
    let mut twice = current.visits[1].clone();
    twice.occurrence = 2;
    twice.frame = 2570;
    current.visits.insert(3, twice.clone());
    assert_eq!(current.matching_frame(&other, 2578, None), None);
    twice.frame = 5190;
    other.visits.insert(3, twice);
    assert_eq!(current.matching_frame(&other, 2578, None), Some(5206));
    assert_eq!(current.matching_frame(&other, 2600, None), Some(5213));
    assert_eq!(current.matching_frame(&other, 2570, Some(1)), Some(5105));
}

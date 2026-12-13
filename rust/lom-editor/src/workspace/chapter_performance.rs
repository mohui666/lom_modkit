// Manual performance matrix. Timings are measurements, not CI thresholds.
#[test]
#[ignore = "Windows editor timing exercise"]
fn chapter_performance_matrix() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut actors = app.dialogue_actors();
    actors.push(DialogueActor {
        id: "unrelated".into(),
        label: "阿活".into(),
        aliases: vec!["阿活".into()],
    });
    actors.push(DialogueActor {
        id: "player".into(),
        label: "阿活".into(),
        aliases: vec!["阿活".into()],
    });
    let now = Instant::now;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
    let chapter = app.current.clone();
    let draw = |draft: &mut DialogueDraft| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1440., 900.),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = dialogue_ui(ctx, draft, &actors);
            },
        );
    };
    let source = "阿活：师妹，伞还你。\n".repeat(100);
    println!("MATRIX steps,branch,edit50,edit95,index95,stage95,jumpMax,pasteReady,batchPaint,insert,undo,checks (ms)");
    for count in [500usize, 2000, 5000, 10000] {
        for branch in [false, true] {
            let last = format!("say{count}");
            let nodes=(1..=count).map(|i|{
                if branch && i%10==0 && i+2<=count {
                    json!({"id":format!("say{i}"),"type":"choice","options":[{"text":"收下","goto":format!("say{}",i+1)},{"text":"让她留着","goto":format!("say{}",i+2)}]})
                }else{json!({"type":"say","mode":"narrative","id":format!("say{i}"),"text":"师妹，伞还你。"})}
            }).collect::<Vec<_>>();
            let mut story = app.story().clone();
            story["nodes"] = Value::Array(nodes);
            story["start"] = "say1".into();
            app.project.stories.insert(chapter.clone(), story);
            app.track();
            app.flush();
            app.undo.clear();
            app.redo.clear();
            app.selected = count - 1;
            app.chapter_view();
            let _ = app.preview.state_versioned(
                &app.project.stories[&chapter],
                &last,
                app.document_revision,
            );
            let (mut edit, mut index, mut stage) = (vec![], vec![], vec![]);
            let mut phrase = String::new();
            for c in "唐门夜雨小师妹来到屋檐下递给我一把纸伞，赵活抬头。".chars()
            {
                phrase.push(c);
                let start = now();
                let mut line = app.story()["nodes"][count - 1].clone();
                line["text"] = phrase.clone().into();
                app.replace_authored_step(line, None);
                app.track();
                edit.push(ms(start));
                let start = now();
                assert_eq!(app.chapter_view().ids[count - 1], last);
                index.push(ms(start));
                let start = now();
                let state = app.preview.state_versioned(
                    &app.project.stories[&chapter],
                    &last,
                    app.document_revision,
                );
                assert_eq!(state["dialog"]["text"], phrase);
                stage.push(ms(start));
            }
            app.flush();
            for numbers in [&mut edit, &mut index, &mut stage] {
                numbers.sort_by(f64::total_cmp);
            }
            let pc = |n: &[f64], p: usize| n[(n.len() - 1) * p / 100];
            let mut jump = 0f64;
            for i in [0, count - 1, 0, count - 1] {
                let start = now();
                app.select_step(i, false, false);
                let id = app.chapter_view().ids[i].clone();
                let _ = app.preview.state_versioned(
                    &app.project.stories[&chapter],
                    &id,
                    app.document_revision,
                );
                assert_eq!(app.selected, i);
                jump = jump.max(ms(start));
            }
            let start = now();
            let mut draft = DialogueDraft {
                chapter: chapter.clone(),
                anchor: Some(last.clone()),
                source: source.clone(),
                parsed_source: source.clone(),
                rows: parse_dialogue(&source, &actors),
                focus: false,
                composing: false,
                error: None,
            };
            draw(&mut draft);
            let ready = ms(start);
            let start = now();
            draw(&mut draft);
            let paint = ms(start);
            apply_same_speaker(
                &mut draft.rows,
                "阿活",
                &Speaker::Character("player".into()),
            );
            let start = now();
            app.insert_dialogue_rows(&chapter, Some(&last), &draft.rows)
                .unwrap();
            let insert = ms(start);
            assert_eq!(app.story()["nodes"].as_array().unwrap().len(), count + 100);
            let start = now();
            app.undo();
            let undo = ms(start);
            assert_eq!(app.story()["nodes"][count - 1]["text"], phrase);
            let start = now();
            let _ = lom_core::release::compiler_issues_with_catalog(
                &chapter,
                app.story(),
                &app.catalog.data,
            );
            let _ = lom_core::release::find_stage_issues(app.story());
            let checks = ms(start);
            println!("MATRIX {count},{branch},{:.3},{:.3},{:.3},{:.3},{jump:.3},{ready:.3},{paint:.3},{insert:.3},{undo:.3},{checks:.3}",pc(&edit,50),pc(&edit,95),pc(&index,95),pc(&stage,95));
        }
    }
}

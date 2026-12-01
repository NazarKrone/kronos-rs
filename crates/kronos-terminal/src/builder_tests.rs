// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Tests of the builder: renaming, the Share panel and the Organize button.

use super::*;

mod rename_tests {
    use super::*;

    #[test]
    fn rename_accepts_unique_and_rejects_empty_or_taken() {
        let others = ["Alpha", "Beta"];
        let go = |typed: &str| decide_rename("Mine", typed, others.iter().copied());
        assert_eq!(go("Gamma "), Rename::Apply("Gamma".into()));
        assert_eq!(go("Beta"), Rename::Reject("Beta".into()));
        assert_eq!(go("   "), Rename::Reject(String::new()));
        assert_eq!(go("Mine"), Rename::Keep);
    }
}

mod share_tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct State {
        b: BuilderState,
        current: Preset,
        imported: Vec<Preset>,
    }

    fn harness(text: &str) -> Harness<'static, State> {
        let state = State {
            b: BuilderState {
                share_open: true,
                share_text: text.to_string(),
                ..BuilderState::default()
            },
            current: Preset::example_band_reclaim("BTC"),
            imported: Vec::new(),
        };
        let mut h = Harness::builder()
            .with_size(Vec2::new(900.0, 700.0))
            .with_context_setup(crate::theme::install)
            .build_ui_state(
                |ui, s: &mut State| {
                    if let Some(p) = share_window(ui.ctx(), &mut s.b, Some(&s.current)) {
                        s.imported.push(p);
                    }
                },
                state,
            );
        h.run_steps(3);
        h
    }

    #[test]
    fn importing_valid_text_hands_back_the_strategy_and_closes() {
        let mut p = Preset::example_band_reclaim("ETH");
        p.name = "From a friend".into();
        let text = format!("Here you go:\n```json\n{}\n```", share::strategy_text(&p));
        let mut h = harness(&text);
        h.get_by_label("Import").click();
        h.run_steps(3);
        assert_eq!(h.state().imported, vec![p]);
        assert!(!h.state().b.share_open, "panel closes after a good import");
        assert!(h.state().b.share_text.is_empty(), "box is cleared");
    }

    #[test]
    fn importing_garbage_shows_the_error_and_keeps_the_text() {
        let mut h = harness("this is not a strategy");
        h.get_by_label("Import").click();
        h.run_steps(3);
        assert!(h.state().imported.is_empty());
        assert!(h.state().b.share_open);
        assert_eq!(h.state().b.share_text, "this is not a strategy");
        h.get_by_label("No strategy found in the pasted text");
    }
}

mod organize_tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn harness() -> Harness<'static, bool> {
        let mut h = Harness::builder()
            .with_size(Vec2::new(300.0, 80.0))
            .with_context_setup(crate::theme::install)
            .build_ui_state(|ui, tidy: &mut bool| organize_button(ui, tidy), false);
        h.run_steps(2);
        h
    }

    #[test]
    fn organize_does_nothing_until_clicked() {
        let h = harness();
        assert!(!*h.state());
    }

    #[test]
    fn clicking_organize_asks_for_a_tidy() {
        let mut h = harness();
        h.get_by_label("Organize").click();
        h.run_steps(2);
        assert!(*h.state());
    }
}

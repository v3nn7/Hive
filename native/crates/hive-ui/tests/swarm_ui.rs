// SPDX-License-Identifier: MPL-2.0

use hive_ui::hive_ai::{DroneStatus, HiveAiState, SwarmSection};
use hive_ui::hive_diff_syntax::{DiffSyntaxKind, tokenize_diff_line};
use hive_ui::hive_swarm_graph::{SwarmGraphFilter, SwarmGraphState};

#[test]
fn swarm_section_defaults_to_overview_and_switches() {
    let mut state = HiveAiState::default();
    assert_eq!(state.swarm_section, SwarmSection::Overview);

    for section in [
        SwarmSection::Board,
        SwarmSection::Members,
        SwarmSection::Graph,
        SwarmSection::Overview,
    ] {
        state.set_swarm_section(section);
        assert_eq!(state.swarm_section, section);
    }
}

#[test]
fn diff_tokens_preserve_every_character() {
    let line = "+fn main() { println!(\"héllo\"); }";
    let tokens = tokenize_diff_line(line, "src/main.rs");
    let reconstructed: String = tokens.iter().map(|token| token.text.as_str()).collect();

    assert_eq!(reconstructed, line);
}

#[test]
fn rust_added_line_has_non_plain_syntax_coloring() {
    let tokens = tokenize_diff_line("+fn main() { println!(\"hello\"); }", "src/main.rs");

    assert!(
        tokens
            .iter()
            .any(|token| token.kind != DiffSyntaxKind::Plain),
        "Rust keywords or strings should receive syntax coloring"
    );
}

#[test]
fn swarm_graph_syncs_empty_and_populated_drone_lists() {
    let mut state = HiveAiState::default();
    state.drones[0].status = DroneStatus::Running;
    state.drones[0].role = "@reviewer".to_string();
    state.drones[1].status = DroneStatus::Editing;
    state.drones[2].status = DroneStatus::Done;

    let mut graph = SwarmGraphState::default();
    for (filter, expected) in [
        (SwarmGraphFilter::Hive, state.drones.len()),
        (SwarmGraphFilter::Mentions, 1),
    ] {
        graph.set_filter(filter);
        graph.sync_drones(&[]);
        assert_eq!(graph.filter, filter);
        assert_eq!(graph.visible_count(), 0);

        graph.sync_drones(&state.drones);
        assert_eq!(graph.filter, filter);
        assert_eq!(graph.visible_count(), expected);
    }

    graph.sync_drones(&[]);
}

use super::*;

#[test]
fn command_parser_and_registry() {
    assert_eq!(
        tokens(r#"echo "A  B" "" "Łódź \"abc\"""#).unwrap(),
        ["echo", "A  B", "", "Łódź \"abc\""]
    );
    assert!(tokens("echo \"missing").is_err());
    let c = Console::default();
    assert!(c.lookup("get").is_none() && c.lookup("set").is_none());
    for name in VAR_TABLE.iter().map(|t| t.0).chain(switch::ALL.iter().map(|s| s.name)) {
        assert!(c.lookup(&format!("ai.{name}")).unwrap().variable());
    }
}

#[test]
fn dim_description_white_usage_and_neutral_invalid_arguments() {
    let mut c = Console::default();
    c.context.session = Some(Arc::new(View {
        active: 6,
        ..Default::default()
    }));
    c.run("help ai.usepioneers");
    let last = c.lines.len();
    assert_eq!(c.lines[last - 3].sections[0].format.color, output::DESCRIPTION);
    assert_eq!(c.lines[last - 2].text, "Usage:");
    assert_eq!(c.lines[last - 2].sections[0].format.color, output::REPLY);
    assert_eq!(c.lines[last - 1].text, "AI.UsePioneers <player> [value]");
    c.run("AI.UsePioneers 1");
    assert_eq!(c.lines.back().unwrap().text, "AI.UsePioneers for Player_1 is 2");
    c.run("AI.UsePioneers 0 2");
    assert!(c.request.is_none());
    c.run("game_speed 2");
    assert_eq!(c.request.take().unwrap().action, Action::Speed(2));
    c.run("AI.UsePioneers 1 5");
    assert_eq!(c.lines.back().unwrap().sections[0].format.color, output::REPLY);
    assert!(c.request.is_none());
    c.run("sv_cheats");
    assert_eq!(c.lines.back().unwrap().text, "sv_cheats is FALSE");
    for switch in switch::ALL {
        Arc::get_mut(c.context.session.as_mut().unwrap())
            .unwrap()
            .policy
            .enabled = true;
        c.run(&format!("AI.{} 0 false", switch.name));
        assert!(matches!(
            c.request.take().unwrap().action,
            Action::Ai {
                player: 0,
                value: 0,
                ..
            }
        ));
    }
}

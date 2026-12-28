use super::layout::*;
use super::*;
use crate::Rect;

fn setting(label: &str, control: Control) -> Row {
    Row::Setting(Setting { label: label.into(), control, changed: false, tag: None })
}

fn page() -> SettingsView {
    let mut rows = vec![
        Row::Heading { title: "GERAÇÃO DE QUADROS".into(), note: None, major: false },
        setting("Geração de quadros", Control::Stepper { value: "desativado".into(), index: 0, count: 4 }),
        setting("HDR", Control::Switch(true)),
        setting("Brilho máximo", Control::Slider { value: "1000 nits".into(), fraction: 0.5 }),
        setting("Habilidade especial", Control::Key { text: "CapsLock, Mouse4".into(), listening: false }),
        setting("Restaurar mouse e teclado", Control::Button("Restaurar".into())),
        setting("Resolução", Control::Fixed("1920×1080".into())),
    ];
    rows.extend(vec![setting("Sombras", Control::Switch(false)); 10]);
    rows.push(Row::Heading {
        title: "SUBSTITUIÇÕES DA ENGINE".into(),
        note: Some("Opções de console não testadas no PC. ".repeat(2)),
        major: true,
    });
    rows.extend(vec![setting("Sombras do sol", Control::Switch(true)); 12]);
    SettingsView {
        from_pause: false,
        screen: Screen::Settings,
        version: "0.8.1".into(),
        tabs: [
            "TELA", "CONTROLES", "ATALHOS", "HUD E ESTATÍSTICAS",
            "MEMÓRIA", "UPSCALING", "QUADROS", "QUALIDADE",
        ].map(String::from).into(),
        tab: 0,
        limiter: None,
        fps: Some(60.0),
        vram: Some(Vram::default()),
        rows,
        selected: 1,
        scroll: 0.0,
        info: Info {
            title: "Geração de quadros".into(),
            notice: None,
            about: "Quadros gerados entre os quadros do jogo para movimento mais suave.".into(),
            facts: vec![("Aplica".into(), "Agora".into()), ("Padrão".into(), "desativado".into())],
            default_label: Some("Padrão: desativado".into()),
            options: vec![
                ("desativado".into(), true),
                ("2×".into(), false),
                ("3×".into(), false),
                ("4×".into(), false),
            ],
            apply_note: Some("Passa a valer imediatamente.".into()),
            footnote: Some("Padrão: o valor automático escolhido pela camada ou pelo jogo.".into()),
            reset: true,
        },
        status: None,
        hints: vec![],
        hover: None,
        prompt: InputPrompt::Xbox,
        ask_reset: None,
    }
}

fn control(view: &SettingsView, index: usize) -> Rect {
    let list = List::new(view);
    let (_, row, _) = list.visible_rows().find(|(i, _, _)| *i == index).unwrap();
    let Row::Setting(setting) = &view.rows[index] else { panic!("expected setting") };
    control_rect(&setting.control, row.center().y)
}

#[test]
fn pointer_hits_controls_tabs_options_and_footer_buttons() {
    let view = page();
    assert_eq!(view.target(PREV_BADGE.center()), Some(Target::PrevTab));
    let strip = TabStrip::new(&view);
    assert_eq!(view.target(strip.next_badge.center()), Some(Target::NextTab));
    for i in 0..4 {
        let rect = strip.screen_rect(i).unwrap();
        assert_eq!(view.target(rect.center()), Some(Target::Tab(i)));
    }

    let list = List::new(&view);
    let (_, row1, _) = list.visible_rows().find(|(i, _, _)| *i == 1).unwrap();
    let step = stepper_hit(row1.center().y);
    assert_eq!(view.target(step.next.center()), Some(Target::Next(1)));
    // index == 0, so previous arrow falls back to selecting the row
    assert_eq!(view.target(step.previous.center()), Some(Target::Row(1)));

    assert_eq!(view.target(control(&view, 2).center()), Some(Target::Switch(2)));
    assert_eq!(view.target(control(&view, 3).center()), Some(Target::Slider(3, 0.5)));
    assert_eq!(view.target(control(&view, 4).center()), Some(Target::Press(4)));
    assert_eq!(view.target(control(&view, 5).center()), Some(Target::Press(5)));
    assert_eq!(view.target(control(&view, 6).center()), Some(Target::Row(6)));

    let info = InfoLayout::new(&view);
    assert_eq!(info.option_rects.len(), 4);
    for &(idx, rect) in &info.option_rects {
        assert_eq!(view.target(rect.center()), Some(Target::OptionChoice(idx)));
    }

    for item in footer_items(&view) {
        assert_eq!(view.target(item.rect.center()), Some(item.target));
    }

    let thumb = List::new(&view).thumb().unwrap();
    assert!(matches!(view.target(thumb.center()), Some(Target::Scrollbar(_))));
    assert_eq!(view.target(Point::new(-1.0, LIST.y)), None);
}

#[test]
fn reset_confirmation_modal_blocks_background_targets_and_exposes_yes_no() {
    let mut view = page();
    view.ask_reset = Some(ResetPrompt {
        title: "REDEFINIR ABA?".into(),
        body: "Restaurar todas as opções desta aba para os valores padrão?".into(),
        yes: "SIM".into(),
        no: "NÃO".into(),
    });
    assert_eq!(view.target(PREV_BADGE.center()), None);
    assert_eq!(view.target(control(&view, 2).center()), None);
    let items = footer_items(&view);
    assert_eq!(items.len(), 2);
    assert_eq!(view.target(items[0].rect.center()), Some(Target::ConfirmSelection));
    assert_eq!(view.target(items[1].rect.center()), Some(Target::CancelReset));
    let pic = view.draw(&Theme::KALIW, 1.0);
    assert_eq!((pic.width, pic.height), (1920, 1080));
}

#[test]
fn long_labels_leave_room_for_tags_and_controls() {
    let mut setting = Setting {
        label: "Distância de textura dos modelos detalhados".into(),
        control: Control::Fixed("1920×1080".into()),
        changed: true,
        tag: Some("Ambiente".into()),
    };
    assert_eq!(row_label(&setting, 200.0).text, setting.label);
    setting.label = setting.label.repeat(4);
    let shortened = row_label(&setting, 200.0);
    assert!(shortened.text.ends_with('…'));
    assert!(shortened.tag.unwrap().right() <= CONTROL_RIGHT);
}

#[test]
fn partial_rows_only_receive_hits_inside_the_clip() {
    let mut view = page();
    let switch = control(&view, 2).center();
    view.scroll = switch.y - LIST.y;
    assert_eq!(view.target(Point::new(switch.x, LIST.y - 1.0)), None);
    assert_eq!(view.target(Point::new(switch.x, LIST.y + 1.0)), Some(Target::Switch(2)));
    let bottom = control(&view, 12).center();
    view.scroll += bottom.y - LIST.bottom();
    assert_eq!(view.target(Point::new(bottom.x, LIST.bottom() - 1.0)), Some(Target::Switch(12)));
    assert_eq!(view.target(Point::new(bottom.x, LIST.bottom())), None);
}

#[test]
fn drag_continues_outside_the_control_and_clamps_at_either_end() {
    let mut view = page();
    let x = control(&view, 3).center().x;
    let before = Point::new(-100.0, -100.0);
    let after = Point::new(SIZE.width + 100.0, SIZE.height + 100.0);
    view.scroll = view.scroll_most();
    assert_eq!(view.slider_fraction(3, before), 0.0);
    assert!((view.slider_fraction(3, Point::new(x, after.y)) - 0.5).abs() < 0.001);
    assert_eq!(view.slider_fraction(3, after), 1.0);
    assert_eq!(view.scroll_at(before), 0.0);
    assert_eq!(view.scroll_at(after), view.scroll);
}

#[test]
fn navigation_keeps_each_row_and_its_heading_visible() {
    let mut view = page();
    let most = view.scroll_most();
    for start in [0.0, most * 0.5, most] {
        for i in 0..view.rows.len() {
            view.scroll = start;
            view.scroll = view.scroll_to(i);
            let list = List::new(&view);
            let (_, rect, _) = list.visible_rows().find(|(n, _, _)| *n == i).unwrap();
            assert!(rect.y >= LIST.y && rect.bottom() <= LIST.bottom());
            if i > 0 && matches!(view.rows[i - 1], Row::Heading { .. }) {
                let (_, heading, _) = list.visible_rows().find(|(n, _, _)| *n == i - 1).unwrap();
                assert!(heading.y >= LIST.y);
            }
            assert_eq!(view.scroll_to(i), view.scroll);
        }
    }
    assert_eq!(view.scroll_to(1), 0.0);
    view.scroll = 0.0;
    assert_eq!(view.scroll_to(view.rows.len() - 1), most);
}

#[test]
fn empty_page_has_no_scroll_or_row_targets() {
    let mut view = page();
    view.rows.clear();
    view.tabs.clear();
    view.info = Info::default();
    view.vram = None;
    view.scroll = 100.0;
    assert_eq!(view.scroll_most(), 0.0);
    assert_eq!(view.scroll_at(TRACK.center()), 0.0);
    assert_eq!(view.scroll_to(0), 0.0);
    assert_eq!(view.slider_fraction(0, LIST.center()), 0.0);
    assert_eq!(view.target(LIST.center()), None);
    assert_eq!(view.target(TRACK.center()), None);
    let picture = view.draw(&Theme::KALIW, 1.0);
    assert_eq!((picture.width, picture.height), (SIZE.width as u32, SIZE.height as u32));
}

#[test]
fn translucent_plum_backdrop_respects_opacity_and_solid_ink() {
    let theme = Theme::KALIW;
    for (opacity, alpha) in [(40, 102), (80, 204), (100, 255)] {
        let p = page().draw_with_opacity(&theme, 1.0, opacity);
        assert_eq!(p.corner, 0);
        assert_eq!(p.alpha[0], alpha);
        assert!(p.alpha.iter().filter(|&&a| a == alpha).count() > p.alpha.len() / 3);
        assert!(p.pixels.iter().zip(&p.alpha).any(|(&rgb, &a)| a == 255 && rgb == WHITE.0));
        assert!(p.pixels.iter().zip(&p.alpha).any(|(&rgb, &a)| a == 255 && rgb == PINK.0));
    }
}

#[test]
fn playstation_footer_badges_draw_distinct_vector_symbols() {
    let mut view = page();
    view.prompt = InputPrompt::PlayStation;
    let pic = view.draw(&Theme::KALIW, 1.0);
    let items = footer_items(&view);
    let mut crops = Vec::new();
    for item in items.iter().filter(|it| !matches!(it.key, FooterKey::Tab)) {
        let x0 = (item.glyph_cx - 12.0).round() as usize;
        let y0 = (FOOT_Y - 12.0).round() as usize;
        let mut pixels = Vec::with_capacity(24 * 24);
        for y in y0..y0 + 24 {
            for x in x0..x0 + 24 {
                pixels.push(pic.pixels[y * pic.width as usize + x]);
            }
        }
        assert!(pixels.iter().any(|&p| p == INK.0), "symbol missing for {}", item.label);
        crops.push(pixels);
    }
    assert_eq!(crops.len(), 4);
    for i in 0..crops.len() {
        for j in i + 1..crops.len() {
            assert_ne!(crops[i], crops[j], "footer badges {i} and {j} must differ");
        }
    }
}

#[test]
fn native_pause_background_is_hidden_in_every_panel() {
    let mut view = page();
    view.from_pause = true;
    for screen in [Screen::Settings, Screen::Mods, Screen::Online] {
        view.screen = screen;
        let pic = view.draw_with_opacity(&Theme::KALIW, 1.0, 40);
        assert!(pic.alpha.iter().all(|a| *a == 255));
    }
}

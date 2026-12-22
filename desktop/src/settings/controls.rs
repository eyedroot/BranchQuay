use crate::{State, design::*};
use rune::{El, PopupItem, PopupMenu, Tx};
use std::rc::Rc;

pub(crate) type OptionAction = (String, String, Box<dyn Fn(&mut State)>);

pub(crate) fn select(
    _s: &State,
    p: Palette,
    key: &'static str,
    current: &str,
    options: Vec<OptionAction>,
) -> El {
    let mut menu = PopupMenu::new();
    for (id, title, _) in &options {
        menu = menu.item(PopupItem::new(id.clone(), title.clone()).checked(title == current));
    }
    let options = Rc::new(options);
    control_row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(current.to_owned())
        .h(30.)
        .w(if key == "site-idle" { 134. } else { 192. })
        .px(10.)
        .radius(6.)
        .fill(p.field)
        .border(1., p.line)
        .hover(p.hover)
        .child(
            label(current, 12.5, p.ink)
                .grow(1.)
                .min_w(0.)
                .help_when_truncated(current.to_owned()),
        )
        .child(icon("selector", 15., p.muted))
        .on_press(move |_s: &mut State, tx: &mut Tx| {
            let options = options.clone();
            tx.popup_menu(menu.clone(), key, move |s: &mut State, picked, tx| {
                if let Some((_, _, action)) =
                    picked.and_then(|id| options.iter().find(|(key, _, _)| key == id))
                {
                    action(s);
                    s.finish_action(tx);
                }
            });
        })
}

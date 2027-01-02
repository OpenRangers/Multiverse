//! Код кнопок стиля исполняется и у квестов из главного меню, без мира.
//! Доступны только свойства текущей формы и настройки экрана. Неподдержанный
//! вызов отменяет изменения раскладки целиком.
use super::Form;
use mv_script::{ScriptHost, Value, run::Ctx};

struct Layout<'a> {
    form: &'a mut Form,
    style: u8,
    local: mv_script::StubHost,
}
impl ScriptHost for Layout<'_> {
    fn rnd(&mut self, a: i32, b: i32) -> i32 {
        self.local.rnd(a, b)
    }
    fn system_seed(&mut self) -> &mut u32 {
        self.local.system_seed()
    }
    fn change_state(&mut self, _: u32, _: i32) {}
    fn call(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        use Value::{Int, Str};
        let f = &mut *self.form;
        if let ("GetGameOptions", [Str(k)]) = (name, args) {
            return Some(Int(match k.as_str() {
                "ResolutionX" => f.size.0,
                "ResolutionY" => f.size.1,
                "PQuestStyle" => i32::from(self.style) - 1,
                _ => return None,
            }));
        }
        let [Str(form), Str(element), rest @ ..] = args else {
            return None;
        };
        if !form.is_empty() && form != &f.screen {
            return None;
        }
        let id = f.path(element)?;
        let node = &mut f.nodes[id];
        match (name, rest) {
            ("UICheckElement", [Str(k)]) => {
                return Some(Int(match k.as_str() {
                    "PosX" => node.pos.0,
                    "PosY" => node.pos.1,
                    _ => return None,
                }));
            }
            ("InterfacePos", [x, y, z]) => {
                node.pos = (x.as_i64() as i32, y.as_i64() as i32);
                node.depth = z.as_f64();
            }
            ("InterfaceSize", [w, h]) => node.size = (w.as_i64() as i32, h.as_i64() as i32),
            ("InterfaceState", [] | [_]) => {
                let button = node.kind == crate::forms::Kind::Button;
                if let [v] = rest {
                    let v = v.as_i64();
                    node.active = v > 0;
                    if button && v > 1 {
                        node.btn.disable = v == 2;
                    }
                }
                return Some(Int(if !node.active {
                    0
                } else if button && node.btn.disable {
                    2
                } else {
                    1
                }));
            }
            ("InterfaceImage", [Str(key)]) => {
                node.p.insert("Image".into(), key.clone());
            }
            _ => return None,
        }
        Some(Int(1))
    }
}

pub(super) fn apply(form: &mut Form, style: u8) {
    let Some(src) = form
        .find(&format!("Style{style}"))
        .and_then(|i| form.nodes[i].param("MvQuestStyleCode"))
    else {
        return;
    };
    let mut updated = form.clone();
    let mut host = Layout {
        form: &mut updated,
        style,
        local: Default::default(),
    };
    let result = mv_script::lang::compile(src)
        .and_then(|code| Ctx::new(&mut vec![], &mut vec![], &mut host).run(&code));
    match result {
        Ok(_) => {
            // На экранах шире или выше исходной картинки продолжаем
            // подложку до края панели. Иначе за частью строк виден фон меню.
            for name in ["BGUpperTextImage", "BGLowerTextImage"] {
                if let Some(id) = updated.find(name)
                    && let Some(parent) = updated.nodes[id].parent
                {
                    let size = updated.nodes[parent].size;
                    let n = &mut updated.nodes[id];
                    if n.pos.0 > 0 || n.pos.0 + n.size.0 < size.0 {
                        n.pos.0 = 0;
                        n.size.0 = size.0;
                        n.p.insert("KindX".into(), "RightFill".into());
                    }
                    if n.pos.1 + n.size.1 < size.1 {
                        n.size.1 = size.1 - n.pos.1;
                        n.p.insert("KindY".into(), "TopFill".into());
                    }
                }
            }
            updated.relayout();
            *form = updated;
        }
        Err(e) => eprintln!("PlanetQuest.Style{style}: {e}"),
    }
}

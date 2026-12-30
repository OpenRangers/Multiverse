use crate::forms::draw::label_look;
use crate::forms::{Form, Kind, Rect, label, res::Res};

const WIDTH: i32 = 588;
const STEP_MS: u64 = 20;
const TITLE: &str = "105,235,235";
const NAME: &str = "255,255,255";

pub fn scroll_y(view: i32, total: i32, t: u64) -> i32 {
    let period = (view + total).max(1) as u64;
    view - (t / STEP_MS % period) as i32
}

pub struct About {
    total: i32,
    view: i32,
    t0: Option<u64>,
}

impl About {
    pub fn open(form: &mut Form, res: &mut Res) -> Self {
        let font = res.font("Font.2Authors");
        let sep_h = res.frame("Bm.FormAbout2.2Line").map_or(2, |r| r.3 as i32);
        let items: Vec<(String, String)> = res
            .cfg
            .lang
            .block("FormAbout")
            .map(|b| {
                b.items
                    .iter()
                    .filter_map(|it| Some((it.name.clone(), it.value.as_param()?.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let view = form.find("PAbout").map_or(573, |id| form.nodes[id].size.1);
        let Some(strip) = form.find("PAboutI") else {
            return Self {
                total: 0,
                view,
                t0: None,
            };
        };
        let mut y = 0;
        for (k, v) in items {
            match k.as_str() {
                "T" | "N" => {
                    let id = form.add_child(strip, Kind::Label, Rect::new(0, y, WIDTH, 0), 1.0);
                    let n = &mut form.nodes[id];
                    n.text = vec![v];
                    for (pk, pv) in [
                        ("Font", "Font.2Authors"),
                        ("TextColor", if k == "T" { TITLE } else { NAME }),
                        ("AlignX", "Center"),
                        ("AlignY", "Center"),
                        ("WordWrap", "False"),
                    ] {
                        n.p.insert(pk.into(), pv.into());
                    }
                    // Высота — по знакам самой строки: `th + 8`.
                    n.size.1 = font
                        .as_deref()
                        .map_or(20, |f| label::height(f, &n.text, &label_look(n), WIDTH) + 8);
                    y += n.size.1;
                }
                "S" => y += v.trim().parse::<i32>().unwrap_or(0),
                "L" => {
                    let h = sep_h + 4;
                    let id = form.add_child(strip, Kind::Image, Rect::new(0, y, WIDTH, h), 1.0);
                    form.nodes[id]
                        .p
                        .insert("Image".into(), "GI,Bm.FormAbout2.2Line".into());
                    y += h;
                }
                _ => {}
            }
        }
        form.nodes[strip].size = (WIDTH, y.max(1));
        form.nodes[strip].pos.1 = view;
        form.relayout();
        Self {
            total: y,
            view,
            t0: None,
        }
    }

    pub fn tick(&mut self, form: &mut Form, now: u64) {
        let t0 = *self.t0.get_or_insert(now);
        let y = scroll_y(self.view, self.total, now.saturating_sub(t0));
        if let Some(id) = form.find("PAboutI")
            && form.nodes[id].pos.1 != y
        {
            form.nodes[id].pos.1 = y;
            form.relayout();
        }
    }
}

//! Общая для мира и клиента разметка строк диалогов.

/// Метки выделения из Lang.dat. В текстах о доставке и в справке
/// мостика открывающая метка иногда записана как `<cle>` или вторая
/// закрывающая. Восстанавливаем только пару вокруг непустой фразы
/// без других меток. Части текста могут открывать и закрывать цвет
/// в разных строках, поэтому одиночную закрывающую сохраняем.
pub fn dialog_colors(s: &str, start: &str) -> String {
    const END: &str = "<clrEnd>";
    if !s.contains("<cl") {
        return s.to_owned();
    }
    // В переводе SRU перед clrEnd> пропущена открывающая скобка.
    let repaired;
    let mut rest = if s.contains("<clr>") && s.contains(" clrEnd>") {
        repaired = s.replace(" clrEnd>", END);
        &repaired[..]
    } else {
        s
    };
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    while let Some(i) = rest.find("<cl") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let paired = |tail: &str| {
            tail.find('<').is_some_and(|k| {
                !tail[..k].trim().is_empty()
                    && !tail[..k].contains(['\r', '\n'])
                    && tail[k..].starts_with(END)
            })
        };
        if let Some(tail) = rest
            .strip_prefix("<clr>")
            .or_else(|| rest.strip_prefix("<cle>").filter(|t| paired(t)))
        {
            out.push_str(start);
            depth += 1;
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix(END) {
            if depth == 0 && paired(tail) {
                out.push_str(start);
                depth = 1;
            } else {
                out.push_str("</color>");
                depth = depth.saturating_sub(1);
            }
            rest = tail;
        } else {
            out.push('<');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

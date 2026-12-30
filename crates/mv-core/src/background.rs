//! Новая игра с EvoNewBeginnings. Только выбор из формы ML.GameSettings.
//! Изменения мира выполняет сценарий мода.

/// Ключ CharacterBackground и кнопка штатного характера, которую мод
/// нажимает при подтверждении выбора. Первые пять кнопок — Char, затем AltChar.
const STORIES: [(&str, u8); 10] = [
    ("Ranger", 1),
    ("Warrior", 1),
    ("Diplomat", 2),
    ("Trader", 3),
    ("Scientist", 3),
    ("Traitor", 2),
    ("Revolutionary", 4),
    ("Pirat", 5),
    ("Smuggler", 3),
    ("Mercenary", 2),
];

pub fn story(choice: u8) -> Option<(&'static str, u8)> {
    STORIES.get(usize::from(choice.checked_sub(1)?)).copied()
}

/// Номер ключа на проводе. У неизвестного ключа остаётся штатный выбор.
pub fn code(name: &str) -> u8 {
    STORIES
        .iter()
        .position(|s| s.0 == name)
        .map_or(0, |i| i as u8 + 1)
}

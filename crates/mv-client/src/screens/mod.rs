//! Код экранов планеты поверх слоя форм ([`crate::forms`]): расчёт того, что показывают элементы, и привязка к
//! данным сервера.

// Экраны планеты заполняются из вида игрока (`MeView.planet`, `planet_ui`); без сервера — примером (`--form
// GoodsShop --demo`) и тестами.
pub mod about;
pub mod ach_toast;
pub mod achievements;
pub mod announce;
pub mod arcade;
pub mod arena_lobby;
pub mod badge;
pub mod bug_report;

pub mod chameleon_win;
pub mod chat;
pub mod exchange;
pub mod film;
pub mod flow_bar;
pub mod form_sound;
pub mod galaxy;
pub mod game_end;
pub mod game_menu;
pub mod gov;
pub mod hangar;
pub mod hub_pick;
pub mod info;
pub mod info_search;
pub mod infoship;
pub mod intro;
pub mod introduction;
pub mod journal;
pub mod jump;

pub mod load_battle;
pub mod load_quest;
pub mod lobby_chat;
pub mod main_menu;
pub mod menu_quest;
pub mod menu_word;
pub mod messages;
pub mod mods;
pub mod mp_atlas;
pub mod msgbox;
pub mod multiplayer;
pub mod new_game;
pub mod party_board;
pub mod party_lobby;
pub mod pilot;
pub mod planet_info;
pub mod planet_no;
pub mod planet_ui;
pub mod pquest;
pub mod radar;
pub mod rating;
pub mod rewards;
pub mod robot_battle;
pub mod rules;
pub mod save_load;
pub mod score;
pub mod script_ask;
pub mod script_video;
pub mod select_face;
pub mod settings;
pub mod ship;
pub mod shop;
pub mod shop_form;
pub mod space_hud;
pub mod station;
pub mod talk;
pub mod textscroll;
pub mod tq_lobby;
#[allow(dead_code)]
pub mod trade;
pub mod trade_form;

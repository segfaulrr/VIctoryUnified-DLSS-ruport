//! (`VICTORY_MENU_LANG=ru`) The settings menu in Russian: a word for a word, looked up by
//! the English text, so [`super::menu::ITEMS`] and the rest of `menu.rs` stay as they are
//! and a line this table does not know is shown in English.
//!
//! Every letter here has to be one the dot font draws (`super::font::glyph_char`): capital
//! Cyrillic, capital Latin, digits, and `. / - > < * : _ = ( ) + , ! ?`. A label is shown
//! in a field of 27 and a line is cut at 60, which the tests below hold us to.

/// Whether the menu is written in Russian.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_MENU_LANG").is_ok_and(|v| v.eq_ignore_ascii_case("ru")))
}

/// `text` in Russian, or `text` itself where the table has no word for it.
pub(super) fn say(text: &str) -> String {
    if !on() {
        return text.to_owned();
    }
    for (en, ru) in TABLE {
        if *en == text {
            return (*ru).to_owned();
        }
    }
    text.to_owned()
}

/// The English of the menu and its Russian.
#[rustfmt::skip]
pub(super) const TABLE: &[(&str, &str)] = &[
    // The two lines at the top, and the note at the bottom.
    ("SETTINGS                       F1 OR ESC CLOSES", "НАСТРОЙКИ                   F1 ИЛИ ESC ЗАКРЫТЬ"),
    ("UP/DOWN PICK  LEFT/RIGHT CHANGE  ENTER DOES IT", "ВВЕРХ/ВНИЗ ВЫБОР  ВЛЕВО/ВПРАВО МЕНЯТЬ  ENTER ОК"),
    ("* = CHANGED: APPLIES AT THE NEXT START UNLESS LIVE", "* = ИЗМЕНЕНО: ПРИМЕНИТСЯ ПРИ ЗАПУСКЕ, LIVE СРАЗУ"),
    // What each setting is called.
    ("FRAME GENERATION", "ГЕНЕРАЦИЯ КАДРОВ"),
    ("FRAME GEN TYPE", "ТИП ГЕНЕРАЦИИ"),
    ("FRAME RATE CAP", "ПРЕДЕЛ ЧАСТОТЫ КАДРОВ"),
    ("FPS AT THE TOP", "СЧЁТЧИК КАДРОВ СВЕРХУ"),
    ("STATS PANEL (F3)", "ПАНЕЛЬ СТАТИСТИКИ (F3)"),
    ("ALLOW TEARING", "РАЗРЕШИТЬ РАЗРЫВЫ"),
    ("FULLSCREEN (NO BORDER)", "ПОЛНЫЙ ЭКРАН (БЕЗ РАМКИ)"),
    ("MOUSE CAPTURE", "ЗАХВАТ МЫШИ"),
    ("ENGLISH KEYBOARD", "АНГЛИЙСКАЯ РАСКЛАДКА"),
    ("CONSOLE", "КОНСОЛЬ"),
    ("SERIES X PICTURE", "КАРТИНКА SERIES X"),
    ("SERIES S PICTURE", "КАРТИНКА SERIES S"),
    ("DLSS MODEL", "МОДЕЛЬ DLSS"),
    ("LIGHT ESTIMATE", "ОЦЕНКА ОСВЕЩЕНИЯ"),
    ("REFLECTION ESTIMATE", "ОЦЕНКА ОТРАЖЕНИЙ"),
    ("FOG CAP", "ПРЕДЕЛ ТУМАНА"),
    ("RAY TRACING (SLOW, BROKEN)", "ТРАССИРОВКА (МЕДЛЕННО)"),
    ("WATER LIGHT", "СВЕТ В ВОДЕ"),
    ("HEAT HAZE AND DECAL DEFRAG", "МАРЕВО И ДЕФРАГ ДЕКАЛЕЙ"),
    ("EARLY DEPTH TEST", "РАННЯЯ ПРОВЕРКА ГЛУБИНЫ"),
    ("SKIP BIG COPY-BACKS", "БЕЗ БОЛЬШИХ КОПИЙ НАЗАД"),
    ("SOFT VIEWS (NO CUT FREEZES)", "МЯГКИЕ ВИДЫ (НЕ ЗАМИРАЕТ)"),
    ("TEXTURE NO WAIT", "ТЕКСТУРЫ БЕЗ ОЖИДАНИЯ"),
    ("RELAY (SPEED, TRIANGLES)", "ЭСТАФЕТА (БЫСТРО, РИСКИ)"),
    ("CARD STEPS", "ШАГИ НА КАРТЕ"),
    ("INDIRECT BATCH", "ПАЧКА НЕПРЯМЫХ"),
    ("CARD COMPARES FROM (KB)", "КАРТА СРАВНИВАЕТ ОТ (КБ)"),
    ("CONSTANTS HEAP IN PLACE", "КУЧА КОНСТАНТ НА МЕСТЕ"),
    ("THIN LISTS (HEADS MAY BE MISSING)", "ТОНКИЕ СПИСКИ (НЕТ ГОЛОВ)"),
    ("JOIN PARTS", "СШИВАТЬ ЧАСТИ"),
    ("ASYNC SUBMIT (FRAME GEN WITHOUT THIN)", "АСИНХРОННАЯ ПОДАЧА"),
    // The values a setting takes.
    ("ON", "ВКЛ"),
    ("OFF", "ВЫКЛ"),
    ("0 OFF", "0 ВЫКЛ"),
    ("1 (OFF)", "1 (ВЫКЛ)"),
    ("ON IF SUPPORTED", "ВКЛ ЕСЛИ ЕСТЬ"),
    ("AUTO", "АВТО"),
    ("NONE", "НЕТ"),
    ("DEFAULT", "ПО УМОЛЧАНИЮ"),
    ("QUALITY", "КАЧЕСТВО"),
    ("BALANCED", "БАЛАНС"),
    ("PERFORMANCE", "ПРОИЗВОДИТЕЛЬНОСТЬ"),
    ("DLAA (NATIVE)", "DLAA (РОДНОЕ)"),
    ("6X (MOST)", "6X (МАКС)"),
    ("FSR 3 (OLDER CARDS)", "FSR 3 (СТАРЫЕ КАРТЫ)"),
    ("30 (THE GAME)", "30 (КАК В ИГРЕ)"),
    ("SERIES S (FASTER)", "SERIES S (БЫСТРЕЕ)"),
    ("1080P TO 1440P", "1080P В 1440P"),
    ("1280X720 (THE GAME)", "1280X720 (КАК В ИГРЕ)"),
    ("960X540 (FASTEST)", "960X540 (БЫСТРЕЕ)"),
    ("LEFT OUT", "ВЫКЛЮЧЕНО"),
    ("RUN (SLOWER, SMEARS)", "ВКЛ (МЕДЛЕННЕЕ)"),
    // What the lines at the end do.
    ("SAVE AND RESTART NOW", "СОХРАНИТЬ И ПЕРЕЗАПУСТИТЬ"),
    ("SAVE FOR NEXT START", "СОХРАНИТЬ ДО ПЕРЕЗАПУСКА"),
    ("PRELOAD SHADERS (RESTARTS THE GAME)", "ПРОГРЕВ ШЕЙДЕРОВ (ПЕРЕЗАПУСК ИГРЫ)"),
    ("RESET ALL TO PLAY DEFAULTS", "СБРОСИТЬ ВСЁ К ИСХОДНОМУ"),
    ("EXPORT SAVE (TO SAVES IN THE GAME FOLDER)", "ВЫГРУЗИТЬ СОХРАНЕНИЕ В ПАПКУ SAVES"),
    ("IMPORT SAVE (PICK FROM SAVES)", "ЗАГРУЗИТЬ СОХРАНЕНИЕ ИЗ SAVES"),
    ("CLOSE", "ЗАКРЫТЬ"),
    // Importing a save.
    ("IMPORT SAVE                       ESC GOES BACK", "ЗАГРУЗКА СОХРАНЕНИЯ             ESC НАЗАД"),
    ("UP/DOWN PICK  ENTER TWICE IMPORTS IT", "ВВЕРХ/ВНИЗ ВЫБОР  ENTER ДВАЖДЫ ЗАГРУЗИТЬ"),
    ("BACK TO THE SETTINGS", "НАЗАД К НАСТРОЙКАМ"),
    ("ENTER AGAIN: IMPORT IT AND RESTART THE GAME", "ENTER ЕЩЁ РАЗ: ЗАГРУЗИТЬ И ПЕРЕЗАПУСТИТЬ"),
    ("ENTER AGAIN: SAVE, CLOSE THE GAME AND PRELOAD", "ENTER ЕЩЁ РАЗ: СОХРАНИТЬ, ЗАКРЫТЬ И ПРОГРЕТЬ"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every Russian word is drawable, a label fits its field of 27 and a line fits 60.
    #[test]
    fn the_russian_is_drawable_and_fits() {
        for (en, ru) in TABLE {
            for c in ru.chars() {
                assert_ne!(
                    super::super::font::glyph_char(c),
                    super::super::font::glyph('#' as u8),
                    "{ru}: {c} has no dots"
                );
            }
            let n = ru.chars().count();
            assert!(n <= 60, "{ru} is {n} long, over the 60 of a line");
            if en.chars().count() <= 27 {
                assert!(n <= 27, "{ru} is {n} long, over the 27 of a label");
            }
        }
    }

    /// No English text is in the table twice, so a word cannot be looked up two ways.
    #[test]
    fn each_english_text_is_there_once() {
        for (i, (en, _)) in TABLE.iter().enumerate() {
            assert!(!TABLE[..i].iter().any(|(e, _)| e == en), "{en} is in the table twice");
        }
    }
}

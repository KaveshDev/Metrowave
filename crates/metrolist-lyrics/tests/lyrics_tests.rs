use metrolist_lyrics::{
    AgentType, LyricsRomanizer, LyricsTimingKind, MlxBuilder, MlxParser, MlxWordInput,
    lrc_offset_ms, lyrics_timing_kind, parse_ttml_to_mlx,
};

#[test]
fn mlx_builder_and_parser_preserve_songwriters_parts_and_words() {
    let mlx = MlxBuilder::new()
        .meta("Apple", false, None, None, None)
        .song(
            Some("MALU MALU"),
            Some("dia & INDAHKUS"),
            None,
            &["Anangga Surya Dewangga", "Indah Kusuma"],
        )
        .agent("v1", AgentType::Person)
        .song_part("Chorus", Some(25_188), Some(43_788))
        .word_line(
            25_188,
            Some(29_495),
            Some("v1"),
            &[
                MlxWordInput {
                    text: "Pan".into(),
                    start_ms: 25_188,
                    end_ms: 25_388,
                    has_trailing_space: false,
                },
                MlxWordInput {
                    text: "dang".into(),
                    start_ms: 25_388,
                    end_ms: 25_569,
                    has_trailing_space: false,
                },
                MlxWordInput {
                    text: "ku".into(),
                    start_ms: 25_569,
                    end_ms: 25_747,
                    has_trailing_space: true,
                },
                MlxWordInput {
                    text: "ha".into(),
                    start_ms: 25_747,
                    end_ms: 26_035,
                    has_trailing_space: false,
                },
                MlxWordInput {
                    text: "nya".into(),
                    start_ms: 26_035,
                    end_ms: 26_378,
                    has_trailing_space: false,
                },
            ],
        )
        .song_part("Verse", Some(62_344), Some(80_374))
        .line(62_344, Some(64_260), Some("v1"), "Isi pikiranku kamu")
        .build();

    assert!(mlx.contains("songwriters=Anangga Surya Dewangga, Indah Kusuma"));
    assert!(mlx.contains("[part:00:25.188~00:43.788]Chorus"));
    assert!(mlx.contains(
        "<00:25.188>Pan<00:25.388>dang<00:25.569>ku <00:25.747>ha<00:26.035>nya<00:26.378>"
    ));

    let doc = MlxParser::parse(&mlx);
    assert_eq!(
        doc.song.songwriters,
        vec!["Anangga Surya Dewangga", "Indah Kusuma"]
    );
    assert_eq!(doc.song_parts.len(), 2);
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].song_part.as_deref(), Some("Chorus"));
    assert_eq!(doc.lines[1].song_part.as_deref(), Some("Verse"));
    assert_eq!(lyrics_timing_kind(&doc.lines), LyricsTimingKind::WordSynced);
}

#[test]
fn ttml_parser_extracts_songwriters_song_parts_and_blocks_xxe() {
    let ttml = r#"
    <tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
        <head><metadata><ttm:agent type="person" xml:id="v1"/>
            <iTunesMetadata xmlns="http://music.apple.com/lyric-ttml-internal">
                <songwriters><songwriter>Songwriter One</songwriter></songwriters>
            </iTunesMetadata>
        </metadata></head>
        <body>
            <div begin="10.000" end="20.000" itunes:songPart="Chorus">
                <p begin="10.000" end="15.000" ttm:agent="v1">
                    <span begin="10.000" end="12.000">Hello </span>
                    <span begin="12.000" end="15.000">World</span>
                </p>
            </div>
        </body>
    </tt>
    "#;
    let mlx = parse_ttml_to_mlx(
        ttml,
        Some("Hi"),
        Some("Art"),
        "Apple",
        false,
        None,
        None,
        None,
    )
    .unwrap();
    let doc = MlxParser::parse(&mlx);
    assert_eq!(doc.song.songwriters, vec!["Songwriter One"]);
    assert_eq!(doc.song_parts[0].name, "Chorus");
    assert_eq!(doc.lines[0].text, "Hello World");

    assert!(
        parse_ttml_to_mlx(
            "<!DOCTYPE foo><tt/>",
            None,
            None,
            "X",
            false,
            None,
            None,
            None
        )
        .is_err()
    );
}

#[test]
fn applies_lrc_offset_and_romanizes_cjk_korean_cyrillic() {
    let lrc = "[offset: 500]\n[00:10.00]你好";
    assert_eq!(lrc_offset_ms(lrc), 500);
    let doc = MlxParser::parse(lrc);
    assert_eq!(doc.lines[0].time, 10_500);

    assert_eq!(LyricsRomanizer::romanize_mandarin("你好"), "nǐ hǎo");
    assert_eq!(
        LyricsRomanizer::romanize_korean("안녕하세요"),
        "annyeonghaseyo"
    );
    assert_eq!(LyricsRomanizer::romanize_japanese("さくら"), "sakura");
    assert_eq!(LyricsRomanizer::romanize_cyrillic("привет"), "privet");
}

use knot_document::KnotDocumentSession;
use knot_readings::backend::ReadingBackend;
use knot_readings::lua::LuaReadingBackend;
use knot_readings::{
    READING_SURFACE, ReadingBudget, ReadingError, ReadingInput, ReadingResult, ReadingScript,
};

fn input() -> ReadingInput {
    ReadingInput::from_session(&KnotDocumentSession::read_only(
        "memory:sandbox",
        "# Sandbox\n\nOne [link](/target){rel=cites} here.\n",
    ))
    .unwrap()
}

fn evaluate_with(source: &str, budget: ReadingBudget) -> Result<ReadingResult, ReadingError> {
    LuaReadingBackend.run(&ReadingScript::new("sandbox", source), &input(), budget)
}

fn evaluate(source: &str) -> Result<ReadingResult, ReadingError> {
    evaluate_with(source, ReadingBudget::default())
}

fn label_of(source: &str) -> String {
    evaluate(source).unwrap().rows.remove(0).label
}

fn must_not_resolve(call: &str) {
    match evaluate(call) {
        Err(ReadingError::Runtime { message }) => assert!(
            message.contains("nil"),
            "{call} failed for the wrong reason: {message}"
        ),
        Err(ReadingError::Compile { message, .. }) => {
            assert!(!message.is_empty(), "{call} must not compile into anything")
        },
        other => panic!("{call} was not refused: {other:?}"),
    }
}

const ALLOWED_GLOBALS: &[&str] = &[
    "_VERSION",
    "assert",
    "collectgarbage",
    "coroutine",
    "error",
    "getmetatable",
    "ipairs",
    "math",
    "next",
    "pairs",
    "pcall",
    "rawget",
    "rawlen",
    "rawset",
    "select",
    "setmetatable",
    "string",
    "table",
    "tonumber",
    "tostring",
    "type",
    "utf8",
];

#[test]
fn the_reading_surface_is_the_whole_surface() {
    let calls = [
        ("document", r#"return row(document().address)"#),
        ("outline", r#"return row("" .. #outline())"#),
        ("sections", r#"return row("" .. #sections())"#),
        ("folds", r#"return row("" .. #folds())"#),
        ("links", r#"return row("" .. #links())"#),
        ("relations", r#"return row("" .. #relations())"#),
        ("span", r#"return row("s", span(0, 1))"#),
        ("row", r#"return row("r")"#),
        ("note", r#"return note("n", "djot")"#),
        ("text_in", r#"return row(document():text_in(span(0, 1)))"#),
    ];
    assert_eq!(calls.len(), READING_SURFACE.len());
    for (name, call) in calls {
        assert!(
            READING_SURFACE.contains(&name),
            "{name} is callable but not named on the surface"
        );
        assert!(
            evaluate(call).is_ok(),
            "{name} is on the surface but did not resolve"
        );
    }
    for name in READING_SURFACE {
        assert!(
            calls.iter().any(|(called, _)| *called == name),
            "{name} is named on the surface but unexercised"
        );
    }
    let globals = label_of(
        r#"local names = {}
           for name in pairs(_ENV) do names[#names + 1] = name end
           table.sort(names)
           return row(table.concat(names, ","))"#,
    );
    for name in globals.split(',') {
        let named = READING_SURFACE.contains(&name) && name != "text_in";
        assert!(
            named || ALLOWED_GLOBALS.contains(&name),
            "{name} is a global the sandbox did not name: {globals}"
        );
    }
    for name in ALLOWED_GLOBALS {
        assert!(globals.split(',').any(|got| got == *name), "{name} is gone");
    }
}

#[test]
fn no_file_binding_exists() {
    for call in [
        r#"open_file("/etc/passwd")"#,
        r#"File("/etc/passwd")"#,
        r#"read_file("/etc/passwd")"#,
        r#"write_file("out.txt", "x")"#,
        r#"remove_file("out.txt")"#,
        r#"io.open("/etc/passwd")"#,
        r#"io.write("x")"#,
        r#"io.lines("/etc/passwd")"#,
        r#"os.remove("out.txt")"#,
        r#"os.execute("true")"#,
        r#"dofile("/etc/passwd")"#,
        r#"loadfile("/etc/passwd")"#,
    ] {
        must_not_resolve(call);
    }
    assert_eq!(
        label_of(
            r#"return row(tostring(io) .. tostring(os) .. tostring(package) .. tostring(debug))"#
        ),
        "nilnilnilnil"
    );
}

#[test]
fn no_module_or_file_can_be_loaded_from_disk() {
    let directory = tempfile::tempdir().unwrap();
    let sibling = directory.path().join("sibling.lua");
    std::fs::write(&sibling, "return row('borrowed')").unwrap();
    assert!(sibling.exists(), "the sibling script really is on disk");
    let stem = directory.path().join("sibling");
    let stem = stem.to_string_lossy().replace('\\', "/");
    let path = sibling.to_string_lossy().replace('\\', "/");
    for call in [
        format!(r#"return require("{stem}")"#),
        r#"return require("sibling")"#.to_owned(),
        format!(r#"return dofile("{path}")"#),
        format!(r#"return loadfile("{path}")()"#),
        format!(r#"return package.loadlib("{path}", "x")"#),
    ] {
        let outcome = evaluate(&call);
        assert!(
            matches!(outcome, Err(ReadingError::Runtime { .. })),
            "{call} was not refused: {outcome:?}"
        );
    }
    assert_eq!(label_of("return row('not borrowed')"), "not borrowed");
}

#[test]
fn load_and_friends_are_absent() {
    let absent = label_of(
        r#"return row(tostring(load) .. "|" .. tostring(loadstring) .. "|" .. tostring(string.dump)
                      .. "|" .. tostring(setfenv) .. "|" .. tostring(getfenv)
                      .. "|" .. tostring(_G))"#,
    );
    assert_eq!(absent, "nil|nil|nil|nil|nil|nil");
    for source in [
        r#"return load("return row('smuggled')")()"#,
        r#"return loadstring("return row('smuggled')")()"#,
        r#"return (function() return string.dump(function() end) end)()"#,
    ] {
        let outcome = evaluate(source);
        assert!(
            matches!(outcome, Err(ReadingError::Runtime { .. })),
            "{source} was not refused: {outcome:?}"
        );
    }
}

#[test]
fn no_fetch_binding_exists() {
    for call in [
        r#"http_get("https://example.test/")"#,
        r#"fetch("https://example.test/")"#,
        r#"get("https://example.test/")"#,
        r#"request("https://example.test/")"#,
        r#"socket.tcp()"#,
        r#"http.get("https://example.test/")"#,
    ] {
        must_not_resolve(call);
    }
}

#[test]
fn print_and_debug_do_not_exist() {
    assert_eq!(
        label_of(r#"return row(tostring(print) .. "|" .. tostring(debug))"#),
        "nil|nil"
    );
    must_not_resolve(r#"print("noise")"#);
    must_not_resolve(r#"debug.traceback("noise")"#);
    let result = evaluate(r#"return row("only this")"#).unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].label, "only this");
    assert!(result.notes.is_empty());
}

#[test]
fn a_script_cannot_mutate_the_host_input() {
    let before = input();
    let mutated = evaluate(
        r#"local t = document().text
           t = t .. " appended"
           return row(#document().text .. "|" .. #t)"#,
    )
    .unwrap();
    let parts = mutated.rows[0].label.clone();
    let (seen, local) = parts.split_once('|').unwrap();
    assert_ne!(seen, local, "the script edited only its own copy");
    assert_eq!(
        seen.parse::<usize>().unwrap(),
        before.text.len(),
        "the document the script re-read is the host's, unchanged"
    );
    for write in [
        r#"local h = outline(); h[1].label = "rewritten"; return row(h[1].label)"#,
        r#"local d = document(); d.text = "rewritten"; return row(d.text)"#,
        r#"local l = links(); l[1].target = "elsewhere"; return row(l[1].target)"#,
        r#"local s = span(0, 1); s.start = 5; return row("x", s)"#,
        r#"local s = sections()[1]; s.body = nil; return row("x")"#,
        r#"local r = row("x"); r.label = "y"; return r"#,
        r#"local d = document(); d.new_field = 1; return row("x")"#,
        r#"local h = outline(); rawset(h[1], "label", "rewritten"); return row("x")"#,
        r#"local h = outline(); setmetatable(h[1], {}); return row("x")"#,
        r#"local h = outline(); getmetatable(h[1]).__newindex = nil; return row("x")"#,
        r#"local h = outline(); h[1]["label"] = nil; return row("x")"#,
    ] {
        let outcome = evaluate(write);
        assert!(
            matches!(outcome, Err(ReadingError::Runtime { .. })),
            "a reader value accepted a write: {write}: {outcome:?}"
        );
    }
    assert_eq!(
        label_of(
            r#"local own = {label = "a"}; own.label = "b"; local h = outline()
               local copy = {label = h[1].label}; copy.label = "changed"
               return row(own.label .. "|" .. h[1].label .. "|" .. copy.label)"#
        ),
        "b|Sandbox|changed"
    );
    assert_eq!(
        label_of(r#"local h = outline(); h[1] = nil; return row(tostring(h[1]) .. #outline())"#),
        "nil1"
    );
    assert_eq!(input(), before);
}

#[test]
fn readers_hand_back_fresh_values() {
    assert_eq!(
        label_of(r#"return row(tostring(outline()[1] == outline()[1]))"#),
        "false"
    );
}

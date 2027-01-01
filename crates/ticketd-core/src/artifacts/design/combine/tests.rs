use super::*;

/// A side as names and texts. `-` alone stands for a File that was removed.
type Side<'a> = &'a [(&'a str, &'a str)];

fn files<'a>(side: Side<'a>) -> Vec<CombineFile<'a>> {
    side.iter()
        .map(|&(name, text)| CombineFile {
            name,
            role: "design",
            digest: text,
            content: if text == "-" {
                CombineContent::Removed
            } else {
                CombineContent::Bytes(text.as_bytes())
            },
        })
        .collect()
}

/// The combined files as names and texts, with the choices that were asked.
fn run(
    start: Side<'_>,
    yours: Side<'_>,
    theirs: Side<'_>,
    decisions: &BTreeMap<String, CombineSide>,
) -> (BTreeMap<String, String>, Vec<CombineChoice>) {
    let (s, y, t) = (files(start), files(yours), files(theirs));
    let combined = combine(&s, &y, &t, decisions);
    let text = |side: Side<'_>, name: &str| {
        side.iter()
            .find(|(at, _)| *at == name)
            .map(|(_, text)| (*text).to_owned())
            .expect("the side has the file")
    };
    let set = combined
        .files
        .iter()
        .map(|file| {
            let contents = match &file.from {
                CombinedFrom::Yours => text(yours, &file.name),
                CombinedFrom::Theirs => text(theirs, &file.name),
                CombinedFrom::Written(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            };
            (file.name.clone(), contents)
        })
        .collect();
    (set, combined.choices)
}

fn all(side: CombineSide, choices: &[CombineChoice]) -> BTreeMap<String, CombineSide> {
    choices.iter().map(|each| (each.id.clone(), side)).collect()
}

fn set(files: Side<'_>) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect()
}

#[test]
fn what_only_one_side_changed_is_kept() {
    struct Case {
        name: &'static str,
        start: Side<'static>,
        yours: Side<'static>,
        theirs: Side<'static>,
        wanted: Side<'static>,
    }
    let cases = [
        Case {
            name: "one side only, and the same change twice",
            start: &[("a.html", "a"), ("b.html", "b"), ("c.html", "c")],
            yours: &[("a.html", "a2"), ("b.html", "b"), ("c.html", "c2")],
            theirs: &[("a.html", "a"), ("b.html", "b2"), ("c.html", "c2")],
            wanted: &[("a.html", "a2"), ("b.html", "b2"), ("c.html", "c2")],
        },
        Case {
            name: "added and deleted on one side",
            start: &[("a.html", "a"), ("b.html", "b")],
            yours: &[("a.html", "a"), ("b.html", "b"), ("new.html", "n")],
            theirs: &[("a.html", "a")],
            wanted: &[("a.html", "a"), ("new.html", "n")],
        },
        Case {
            name: "lines that do not touch",
            start: &[("a.html", "<h1>Pay</h1>\n<p>x</p>\n<b>Go</b>\n")],
            yours: &[("a.html", "<h1>Pay</h1>\n<p>x</p>\n<b>Pay $76</b>\n")],
            theirs: &[("a.html", "<h1>Secure</h1>\n<p>x</p>\n<b>Go</b>\n")],
            wanted: &[("a.html", "<h1>Secure</h1>\n<p>x</p>\n<b>Pay $76</b>\n")],
        },
    ];
    for case in cases {
        let (got, choices) = run(case.start, case.yours, case.theirs, &BTreeMap::new());
        assert_eq!(choices, [], "{}", case.name);
        assert_eq!(got, set(case.wanted), "{}", case.name);
    }
}

#[test]
fn what_both_changed_is_a_choice() {
    struct Case {
        name: &'static str,
        start: Side<'static>,
        yours: Side<'static>,
        theirs: Side<'static>,
        subject: &'static str,
        said: (&'static str, &'static str),
        yours_wins: Side<'static>,
        theirs_wins: Side<'static>,
    }
    let cases = [
        Case {
            name: "the same words twice, beside a change that fits",
            start: &[("a.html", "<h1>A</h1>\n<p>x</p>\n<b>Go</b>\n")],
            yours: &[("a.html", "<h1>A</h1>\n<p>x</p>\n<b>Pay $76</b>\n")],
            theirs: &[("a.html", "<h1>B</h1>\n<p>x</p>\n<b>Place order</b>\n")],
            subject: "text",
            said: ("Pay $76", "Place order"),
            yours_wins: &[("a.html", "<h1>B</h1>\n<p>x</p>\n<b>Pay $76</b>\n")],
            theirs_wins: &[("a.html", "<h1>B</h1>\n<p>x</p>\n<b>Place order</b>\n")],
        },
        Case {
            name: "a picture that differs",
            start: &[("a.png", "1")],
            yours: &[("a.png", "2")],
            theirs: &[("a.png", "3")],
            subject: "picture",
            said: ("Changed", "Changed"),
            yours_wins: &[("a.png", "2")],
            theirs_wins: &[("a.png", "3")],
        },
        Case {
            name: "deleted on one side, changed on the other",
            start: &[("a.css", "a")],
            yours: &[("a.css", "b")],
            theirs: &[],
            subject: "file",
            said: ("Changed", "Removed"),
            yours_wins: &[("a.css", "b")],
            theirs_wins: &[],
        },
        Case {
            name: "new files with one name",
            start: &[],
            yours: &[("n.html", "1")],
            theirs: &[("n.html", "2")],
            subject: "file",
            said: ("Added", "Added"),
            yours_wins: &[("n.html", "1")],
            theirs_wins: &[("n.html", "2")],
        },
    ];
    for case in cases {
        let (open, choices) = run(case.start, case.yours, case.theirs, &BTreeMap::new());
        let [choice] = choices.as_slice() else {
            panic!("{}: {choices:?}", case.name);
        };
        assert_eq!(choice.subject, case.subject, "{}", case.name);
        assert_eq!(
            (choice.yours.as_str(), choice.theirs.as_str()),
            case.said,
            "{}",
            case.name
        );
        assert_eq!(choice.chosen, None, "{}", case.name);
        assert_eq!(open, set(case.yours_wins), "{}: yours stands", case.name);
        for (side, wanted) in [
            (CombineSide::Yours, case.yours_wins),
            (CombineSide::Theirs, case.theirs_wins),
        ] {
            let decisions = all(side, &choices);
            let (got, asked) = run(case.start, case.yours, case.theirs, &decisions);
            assert_eq!(asked[0].chosen, Some(side), "{}", case.name);
            assert_eq!(got, set(wanted), "{}", case.name);
        }
    }
}

#[test]
fn a_decision_outlives_a_newer_save_only_while_it_fits() {
    let start: Side = &[("a.html", "<b>Go</b>\n-\n<i>one</i>\n")];
    let yours: Side = &[("a.html", "<b>Pay</b>\n-\n<i>uno</i>\n")];
    let theirs: Side = &[("a.html", "<b>Order</b>\n-\n<i>eins</i>\n")];
    let (_, choices) = run(start, yours, theirs, &BTreeMap::new());
    let decisions = all(CombineSide::Theirs, &choices);
    // Current changes one of the two places again.
    let newer: Side = &[("a.html", "<b>Order</b>\n-\n<i>un</i>\n")];
    let (got, asked) = run(start, yours, newer, &decisions);
    assert_eq!(
        asked.iter().map(|each| each.chosen).collect::<Vec<_>>(),
        [Some(CombineSide::Theirs), None]
    );
    assert_eq!(got["a.html"], "<b>Order</b>\n-\n<i>uno</i>\n");
}

#[test]
fn a_removed_file_can_only_be_taken_from_the_side_that_has_it() {
    let (got, choices) = run(
        &[("a.png", "1")],
        &[("a.png", "2")],
        &[("a.png", "-")],
        &BTreeMap::new(),
    );
    assert_eq!((choices[0].can_yours, choices[0].can_theirs), (true, false));
    assert_eq!(choices[0].theirs, "Its File was removed");
    let decisions = all(CombineSide::Theirs, &choices);
    let (kept, asked) = run(
        &[("a.png", "1")],
        &[("a.png", "2")],
        &[("a.png", "-")],
        &decisions,
    );
    assert_eq!(asked[0].chosen, None);
    assert_eq!(kept, got);
}

const LIST: &str = "{\n  \"made_by\": \"me\",\n  \"screens\": [\n    { \"id\": \"pay\", \"title\": \"Payment\", \"file\": \"pay.html\", \"odd\": [1,  2] },\n    { \"id\": \"done\", \"title\": \"Done\", \"file\": \"done.html\" }\n  ]\n}\n";

fn with_pages<'a>(list: &'a str, pay: &'a str, done: &'a str) -> [(&'a str, &'a str); 3] {
    [
        (ARTIFACT_DESIGN_MEMBER, list),
        ("pay.html", pay),
        ("done.html", done),
    ]
}

#[test]
fn the_list_is_combined_by_entry_and_field() {
    let yours = LIST
        .replace("\"title\": \"Done\"", "\"title\": \"Thank you\"")
        .replace(
            "\"done.html\" }",
            "\"done.html\" },\n    { \"id\": \"help\", \"title\": \"Help\", \"file\": \"help.html\" }",
        );
    let theirs = LIST
        .replace(
            "\"odd\": [1,  2] }",
            "\"odd\": [1,  2], \"page\": \"shop\" }",
        )
        .replace("\"me\"", "\"you\"");
    let mut mine = with_pages(&yours, "p", "d").to_vec();
    mine.push(("help.html", "h"));
    let (got, choices) = run(
        &with_pages(LIST, "p", "d"),
        &mine,
        &with_pages(&theirs, "p", "d"),
        &BTreeMap::new(),
    );
    assert_eq!(choices, []);
    // Every byte that neither side changed stays, unknown fields too.
    let wanted = theirs
        .replace("\"title\": \"Done\"", "\"title\": \"Thank you\"")
        .replace(
            "\"done.html\" }",
            "\"done.html\" },\n    { \"id\": \"help\", \"title\": \"Help\", \"file\": \"help.html\" }",
        );
    assert_eq!(got[ARTIFACT_DESIGN_MEMBER], wanted);
    assert_eq!(got["help.html"], "h");
}

#[test]
fn a_field_both_changed_is_a_choice_named_after_its_screen() {
    let yours = LIST.replace("\"title\": \"Payment\"", "\"title\": \"Pay\"");
    let theirs = LIST.replace("\"title\": \"Payment\"", "\"title\": \"Checkout\"");
    let start = with_pages(LIST, "p", "d");
    let (y, t) = (with_pages(&yours, "p", "d"), with_pages(&theirs, "p", "d"));
    let (_, choices) = run(&start, &y, &t, &BTreeMap::new());
    assert_eq!(choices.len(), 1);
    assert_eq!(
        (
            choices[0].title.as_str(),
            choices[0].subject.as_str(),
            choices[0].screens.clone()
        ),
        ("Checkout", "title", vec!["pay".to_owned()])
    );
    let (got, _) = run(&start, &y, &t, &all(CombineSide::Theirs, &choices));
    assert_eq!(got[ARTIFACT_DESIGN_MEMBER], theirs);
}

#[test]
fn a_screen_one_side_removed_and_the_other_changed_takes_its_page_with_it() {
    let without = LIST.replace(
        ",\n    { \"id\": \"done\", \"title\": \"Done\", \"file\": \"done.html\" }",
        "",
    );
    let start = with_pages(LIST, "p", "d");
    let yours = with_pages(LIST, "p", "changed");
    let theirs = [
        (ARTIFACT_DESIGN_MEMBER, without.as_str()),
        ("pay.html", "p"),
    ];
    let (kept, choices) = run(&start, &yours, &theirs, &BTreeMap::new());
    assert_eq!(choices.len(), 1);
    assert_eq!(
        (
            choices[0].title.as_str(),
            choices[0].yours.as_str(),
            choices[0].theirs.as_str()
        ),
        ("Done", "Keep it", "Remove it")
    );
    assert_eq!(kept[ARTIFACT_DESIGN_MEMBER], LIST);
    assert_eq!(kept["done.html"], "changed");
    let (gone, _) = run(&start, &yours, &theirs, &all(CombineSide::Theirs, &choices));
    assert_eq!(gone[ARTIFACT_DESIGN_MEMBER], without);
    assert!(!gone.contains_key("done.html"));
}

#[test]
fn a_shared_file_names_every_screen_it_touches() {
    let page = "<link href=\"all.css\">";
    let mut start = with_pages(LIST, page, page).to_vec();
    start.push(("all.css", "a { color: red }"));
    let mut yours = with_pages(LIST, page, page).to_vec();
    yours.push(("all.css", "a { color: blue }"));
    let mut theirs = with_pages(LIST, page, page).to_vec();
    theirs.push(("all.css", "a { color: green }"));
    let (_, choices) = run(&start, &yours, &theirs, &BTreeMap::new());
    assert_eq!(choices[0].title, "Payment, Done");
    assert_eq!(choices[0].subject, "style");
}

/// Pages often are one long line, so a line says nothing: a choice shows the piece that
/// differs.
#[test]
fn a_choice_shows_the_piece_that_differs() {
    const PAGE: &str = "<style>.scr{color:#111}</style><body><div class=\"scr\"><h1>Payment</h1>\
                        <button class=\"go\">Pay</button><p>We charge your card.</p></div></body>";
    let page = |from: &str, to: &str| PAGE.replacen(from, to, 1);
    let cases = [
        (
            "a button's words",
            page(">Pay<", ">Pay $76<"),
            page(">Pay<", ">Place order<"),
            "button text",
            ("Pay $76", "Place order"),
        ),
        (
            "part of a sentence",
            page("your card", "your card today"),
            page("your card", "your card on Monday"),
            "text",
            (
                "We charge your card today.",
                "We charge your card on Monday.",
            ),
        ),
        (
            "a style",
            page("#111", "#222"),
            page("#111", "#333"),
            "style",
            ("…222…", "…333…"),
        ),
        (
            "what is inside a tag",
            page("class=\"go\"", "class=\"go wide\""),
            page("class=\"go\"", "class=\"go tall\""),
            "code",
            (
                "…<button class=\"go wide\">…",
                "…<button class=\"go tall\">…",
            ),
        ),
    ];
    let start: Side = &[("a.html", PAGE)];
    for (name, yours, theirs, subject, said) in cases {
        let (yours, theirs) = ([("a.html", &*yours)], [("a.html", &*theirs)]);
        let (_, choices) = run(start, &yours, &theirs, &BTreeMap::new());
        let [choice] = choices.as_slice() else {
            panic!("{name}: {choices:?}");
        };
        assert_eq!(
            (choice.subject.as_str(), (&*choice.yours, &*choice.theirs)),
            (subject, said),
            "{name}"
        );
    }
}

#[test]
fn two_sides_that_read_the_same_are_no_choice() {
    let (got, choices) = run(
        &[("a.html", "<b>Go</b>\n")],
        &[("a.html", "<b>Pay</b>  \n")],
        &[("a.html", "<b>Pay</b>\n")],
        &BTreeMap::new(),
    );
    assert_eq!(choices, []);
    assert_eq!(got, set(&[("a.html", "<b>Pay</b>\n")]));
}

use super::{WordsRefused, address_of, find_words, with_words, words_at};

/// The page with `old` changed to `new` at `address`; every other byte as it was.
fn changed(page: &str, old: &str, address: &str, new: &str) -> Result<String, WordsRefused> {
    let at = find_words(page.as_bytes(), old, Some(address))?;
    Ok(String::from_utf8(with_words(page.as_bytes(), at, new)).unwrap())
}

#[test]
fn only_the_words_change() {
    let cases = [
        (
            "a button",
            "<main><button class='a>b'>Pay now</button></main>",
            "body > main:nth-of-type(1) > button:nth-of-type(1)",
            "Pay now",
            "Place order",
            "<main><button class='a>b'>Place order</button></main>",
        ),
        (
            "nested elements, CRLF, a byte order mark and the space around the words",
            "\u{feff}<!doctype html>\r\n<html><head><title>Pay now</title></head>\r\n<body>\r\n  <div>\r\n    <p>\r\n      Pay now\r\n    </p>\r\n  </div>\r\n</body></html>\r\n",
            "body > div:nth-of-type(1) > p:nth-of-type(1)",
            "Pay now",
            "Pay later",
            "\u{feff}<!doctype html>\r\n<html><head><title>Pay now</title></head>\r\n<body>\r\n  <div>\r\n    <p>\r\n      Pay later\r\n    </p>\r\n  </div>\r\n</body></html>\r\n",
        ),
        (
            "character references are read, and new ones written where HTML needs them",
            "<h1>Fish &amp;&nbsp;chips &#8212; &#x41;</h1>",
            "body > h1:nth-of-type(1)",
            "Fish &\u{a0}chips \u{2014} A",
            "<Salt> & vinegar",
            "<h1>&lt;Salt&gt; &amp; vinegar</h1>",
        ),
        (
            "the same words in a script, a style, a comment, an attribute and a template",
            "<script>let a = '<p>Pay</p>';</script><style>p::after{content:\"Pay\"}</style><!-- <p>Pay</p> --><template><p>Pay</p></template><input value=\"Pay\"><p>Pay</p>",
            "body > p:nth-of-type(1)",
            "Pay",
            "Buy",
            "<script>let a = '<p>Pay</p>';</script><style>p::after{content:\"Pay\"}</style><!-- <p>Pay</p> --><template><p>Pay</p></template><input value=\"Pay\"><p>Buy</p>",
        ),
        (
            "the second of two siblings, from an ID, with end tags the page leaves out",
            "<div id=\"cart\"><ul><li>One<li>Two</ul><table><tr><td>Total</table></div>",
            "#cart > ul:nth-of-type(1) > li:nth-of-type(2)",
            "Two",
            "Three",
            "<div id=\"cart\"><ul><li>One<li>Three</ul><table><tr><td>Total</table></div>",
        ),
        (
            "a table whose tbody only the browser writes",
            "<table><tr><td>Total</td></tr></table>",
            "body > table:nth-of-type(1) > tbody:nth-of-type(1) > tr:nth-of-type(1) > td:nth-of-type(1)",
            "Total",
            "Sum",
            "<table><tr><td>Sum</td></tr></table>",
        ),
        (
            "words beside a picture",
            "<button><svg><path d=\"M0\"/></svg> Pay now</button>",
            "body > button:nth-of-type(1)",
            "Pay now",
            "Pay",
            "<button><svg><path d=\"M0\"/></svg> Pay</button>",
        ),
    ];
    for (what, page, address, old, new, expected) in cases {
        assert_eq!(
            changed(page, old, address, new).as_deref(),
            Ok(expected),
            "{what}"
        );
    }
}

#[test]
fn words_that_are_not_certain_are_not_changed() {
    use WordsRefused::{Elsewhere, NotFound, NotText, Repeated};
    let first = "body > button:nth-of-type(1)";
    let cases: [(&str, &[u8], &str, &str, WordsRefused); 8] = [
        (
            "two equal buttons",
            b"<button>Pay</button><button>Pay</button>",
            first,
            "Pay",
            Repeated,
        ),
        (
            "words a script wrote",
            b"<button></button><script>b.textContent='Pay'</script>",
            first,
            "Pay",
            NotFound,
        ),
        (
            "words split over elements",
            b"<button>Pay <b>now</b></button>",
            first,
            "Pay now",
            NotFound,
        ),
        (
            "the page shows another element at this address: a script put one before",
            b"<button>Back</button><button>Pay</button>",
            first,
            "Pay",
            Elsewhere,
        ),
        (
            "an address this file does not have",
            b"<p>Pay</p>",
            first,
            "Pay",
            Elsewhere,
        ),
        (
            "tags that do not match before the words",
            b"<div></span><button>Pay</button></div>",
            "body > div:nth-of-type(1) > button:nth-of-type(1)",
            "Pay",
            Elsewhere,
        ),
        (
            "not UTF-8",
            b"<button>Pay\xff</button>",
            first,
            "Pay",
            NotText,
        ),
        (
            "another encoding said in the page",
            b"<meta charset=\"windows-1252\"><button>Pay</button>",
            first,
            "Pay",
            NotText,
        ),
    ];
    for (what, page, address, old, why) in cases {
        assert_eq!(find_words(page, old, Some(address)), Err(why), "{what}");
    }
}

#[test]
fn a_large_page_keeps_every_other_byte() {
    let filler = "<div><p>Filler text &amp; more</p></div>\r\n".repeat(50_000);
    let page = format!("{filler}<footer><p>Pay</p></footer>{filler}");
    assert!(page.len() > 2_000_000);
    let out = changed(
        &page,
        "Pay",
        "body > footer:nth-of-type(1) > p:nth-of-type(1)",
        "Buy",
    );
    assert_eq!(
        out.as_deref(),
        Ok(page.replace("<p>Pay</p>", "<p>Buy</p>").as_str())
    );
}

#[test]
fn a_new_page_says_where_words_stand_and_what_stands_somewhere() {
    let page = b"<div><p>One</p></div><div><p>Two &amp; three</p></div>";
    let address = "body > div:nth-of-type(2) > p:nth-of-type(1)";
    assert_eq!(address_of(page, "Two & three").as_deref(), Some(address));
    assert_eq!(words_at(page, address).as_deref(), Some("Two & three"));
    assert_eq!(address_of(page, "Four"), None);
    assert_eq!(words_at(page, "body > p:nth-of-type(1)"), None);
}

//! Lists narrowed and ordered by a Project's fields and the assigned Agent.
#![allow(clippy::unwrap_used)] // Setup that fails must fail the test.

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, Days, Local, NaiveDate};
use serde_json::{Value, json};
use ticketd_core::{
    AgentChanges, FieldTest, FieldType, Status, TicketFieldCondition, TicketFieldFilter,
    TicketFilter, TicketOrder, TicketPatch, TicketRow, TicketSort, TicketTagColor, Workspace,
};

struct World {
    _dir: tempfile::TempDir,
    workspace: Workspace,
    project: String,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("w.sqlite3")).unwrap();
    let project = workspace
        .create_project("Press kit", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    World {
        _dir: dir,
        workspace,
        project,
    }
}

impl World {
    fn field(&mut self, name: &str, kind: FieldType) -> String {
        self.workspace
            .add_project_field(&self.project, name, kind, false, &[], None)
            .unwrap()
            .into_iter()
            .find(|field| field.name == name)
            .unwrap()
            .id
    }

    fn option(&mut self, field: &str, name: &str) -> String {
        self.workspace
            .add_field_option(&self.project, field, name, TicketTagColor::Neutral, None)
            .unwrap()
            .into_iter()
            .flat_map(|field| field.options)
            .find(|option| option.name == name)
            .unwrap()
            .id
    }

    fn agent(&mut self, name: &str) -> String {
        self.workspace
            .create_agent(AgentChanges {
                name: Some(name.into()),
                ..Default::default()
            })
            .unwrap()
            .agent
            .id
    }

    fn ticket(&mut self, title: &str, values: &[(&str, Value)]) -> String {
        let values: BTreeMap<String, Value> = values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        self.workspace
            .create_ticket_with_fields(title, Some(&self.project), None, values)
            .unwrap()
            .reference
    }

    fn assign(&mut self, reference: &str, agent: &str) {
        self.workspace
            .change_ticket(
                reference,
                TicketPatch {
                    assigned_agent: Some(Some(agent.into())),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
    }

    fn filter(&self) -> TicketFilter {
        TicketFilter {
            project: Some(self.project.clone()),
            limit: 100,
            ..TicketFilter::default()
        }
    }

    fn rows(&self, filter: &TicketFilter) -> Vec<TicketRow> {
        self.workspace.find_ticket_rows(filter).unwrap()
    }

    fn sorted(&self, by: &str, descending: bool) -> Vec<(String, Option<String>)> {
        let filter = TicketFilter {
            sort: Some(TicketSort {
                by: by.into(),
                descending,
            }),
            ..self.filter()
        };
        self.rows(&filter)
            .into_iter()
            .map(|row| (row.title, row.sort_value))
            .collect()
    }

    /// The titles one field's conditions leave, by title.
    fn matching(&self, field: &str, conditions: &[(FieldTest, &str)]) -> Vec<String> {
        let filter = TicketFilter {
            fields: vec![TicketFieldFilter {
                field: field.into(),
                conditions: conditions
                    .iter()
                    .map(|(is, value)| TicketFieldCondition {
                        is: *is,
                        value: (*value).into(),
                    })
                    .collect(),
            }],
            ..self.filter()
        };
        let mut titles: Vec<String> = self
            .rows(&filter)
            .into_iter()
            .map(|row| row.title)
            .collect();
        assert_eq!(
            self.workspace.count_tickets(&filter).unwrap().total() as usize,
            titles.len()
        );
        titles.sort();
        titles
    }
}

fn titles(rows: &[(String, Option<String>)]) -> Vec<&str> {
    rows.iter().map(|(title, _)| title.as_str()).collect()
}

#[test]
fn every_order_reads_as_people_expect_with_empty_values_last_both_ways() {
    let mut world = world();
    let headline = world.field("Headline", FieldType::Text);
    let words = world.field("Words", FieldType::Number);
    let day = world.field("Publish date", FieldType::Date);
    let channel = world.field("Channel", FieldType::Single);
    let topics = world.field("Topics", FieldType::Multiple);
    let cleared = world.field("Cleared", FieldType::Checkbox);
    // The options' order is the order they were added in, not the alphabet's.
    for name in ["Print", "Blog"] {
        world.option("Channel", name);
    }
    for name in ["studio", "paper"] {
        world.option("Topics", name);
    }
    let a = world.ticket(
        "a",
        &[
            ("Headline", json!("éclair")),
            ("Words", json!(100)),
            ("Publish date", json!("2026-02-01")),
            ("Channel", json!("Blog")),
            ("Topics", json!(["paper"])),
        ],
    );
    let b = world.ticket(
        "b",
        &[
            ("Headline", json!("Zebra")),
            ("Words", json!(9)),
            ("Publish date", json!("2025-12-31")),
            ("Channel", json!("Print")),
            ("Topics", json!(["paper", "studio"])),
            ("Cleared", json!(true)),
        ],
    );
    world.ticket("c", &[("Headline", json!("apple"))]);
    world.ticket("d", &[]);
    let zoe = world.agent("zoe");
    let bea = world.agent("Béa");
    world.assign(&a, &zoe);
    world.assign(&b, &bea);

    let text = world.sorted(&headline, false);
    assert_eq!(titles(&text), ["c", "a", "b", "d"]);
    assert_eq!(text[1].1.as_deref(), Some("éclair"));
    assert_eq!(text[3].1, None);
    assert_eq!(titles(&world.sorted(&headline, true)), ["b", "a", "c", "d"]);
    // Empty ones keep newest first among themselves.
    assert_eq!(titles(&world.sorted(&words, false)), ["b", "a", "d", "c"]);
    assert_eq!(titles(&world.sorted(&words, true)), ["a", "b", "d", "c"]);
    assert_eq!(titles(&world.sorted(&day, false)), ["b", "a", "d", "c"]);
    let choice = world.sorted(&channel, false);
    assert_eq!(titles(&choice), ["b", "a", "d", "c"]);
    assert_eq!(choice[0].1.as_deref(), Some("Print"));
    assert_eq!(titles(&world.sorted(&channel, true)), ["a", "b", "d", "c"]);
    // Several choices count by the first in the options' order, and read in that order.
    let several = world.sorted(&topics, false);
    assert_eq!(titles(&several), ["b", "a", "d", "c"]);
    assert_eq!(several[0].1.as_deref(), Some("studio, paper"));
    // Ticked ones first, whichever way.
    assert_eq!(titles(&world.sorted(&cleared, false))[0], "b");
    assert_eq!(titles(&world.sorted(&cleared, true))[0], "b");
    let agents = world.sorted("agent", false);
    assert_eq!(titles(&agents), ["b", "a", "d", "c"]);
    assert_eq!(agents[0].1.as_deref(), Some("Béa"));
    assert_eq!(
        titles(&world.sorted("created", false)),
        ["a", "b", "c", "d"]
    );
}

#[test]
fn pages_of_tickets_with_shared_and_empty_values_miss_none_and_repeat_none() {
    let mut world = world();
    let words = world.field("Words", FieldType::Number);
    world.field("Channel", FieldType::Single);
    let channel_options = ["Print", "Blog", "Video"].map(|name| world.option("Channel", name));
    let folio = world.agent("Folio");
    // Several pages. The times of a sorted and an unsorted page at 2,100 tickets
    // are in the evidence of the ticket that added this test.
    const TICKETS: usize = 260;
    for index in 0..TICKETS {
        let mut values = Vec::new();
        if index % 3 != 0 {
            values.push(("Words", json!(index % 5)));
        }
        if index % 4 != 0 {
            values.push(("Channel", json!(channel_options[index % 3])));
        }
        let reference = world.ticket(&format!("t{index}"), &values);
        if index % 7 == 0 {
            world.assign(&reference, &folio);
        }
    }
    let channel = world.workspace.project_fields(&world.project).unwrap()[1]
        .id
        .clone();
    for by in [
        words.as_str(),
        channel.as_str(),
        "agent",
        "updated",
        "created",
    ] {
        for (descending, order) in [(false, TicketOrder::Workflow), (true, TicketOrder::Newest)] {
            let mut filter = TicketFilter {
                sort: Some(TicketSort {
                    by: by.into(),
                    descending,
                }),
                order,
                ..world.filter()
            };
            let mut seen = HashSet::new();
            let mut values = Vec::new();
            loop {
                let page = world.workspace.find_ticket_row_page(&filter).unwrap();
                for row in page.rows {
                    assert!(seen.insert(row.reference), "{by}: a ticket appears twice");
                    values.push(row.sort_value);
                }
                let Some(next) = page.next_offset else { break };
                filter.offset = next;
            }
            assert_eq!(seen.len(), TICKETS, "{by}: a ticket is skipped");
            if by == words {
                // Read with --nocapture: one sorted page beside one unsorted page.
                let time = |filter: &TicketFilter| {
                    let start = std::time::Instant::now();
                    world.rows(filter);
                    start.elapsed()
                };
                filter.offset = 0;
                let unsorted = TicketFilter {
                    sort: None,
                    ..filter.clone()
                };
                eprintln!(
                    "first page of {TICKETS}: sorted {:?}, unsorted {:?}",
                    time(&filter),
                    time(&unsorted)
                );
                let filled: Vec<u64> = values
                    .iter()
                    .map_while(|value| value.as_deref().map(|text| text.parse().unwrap()))
                    .collect();
                assert_eq!(filled.len(), TICKETS - TICKETS.div_ceil(3));
                assert!(values[filled.len()..].iter().all(Option::is_none));
                assert!(filled.windows(2).all(|pair| if descending {
                    pair[0] >= pair[1]
                } else {
                    pair[0] <= pair[1]
                }));
            }
        }
    }
}

#[test]
fn each_type_filters_by_its_values_and_by_empty() {
    let mut world = world();
    let headline = world.field("Headline", FieldType::Text);
    let words = world.field("Words", FieldType::Number);
    let day = world.field("Publish date", FieldType::Date);
    let channel = world.field("Channel", FieldType::Single);
    let cleared = world.field("Cleared", FieldType::Checkbox);
    let print = world.option("Channel", "Print");
    let blog = world.option("Channel", "Blog");
    // Weeks start on Monday where the filter says so.
    let today = Local::now().date_naive();
    let monday = today - Days::new(today.weekday().num_days_from_monday().into());
    let iso = |day: NaiveDate| json!(day.to_string());
    let now = world.ticket(
        "now",
        &[
            ("Headline", json!("Café launch")),
            ("Words", json!(100)),
            ("Publish date", iso(monday + Days::new(6))),
            ("Channel", json!("Print")),
            ("Cleared", json!(true)),
        ],
    );
    world.ticket(
        "next",
        &[
            ("Words", json!(500)),
            ("Publish date", iso(monday + Days::new(7))),
            ("Channel", json!("Blog")),
        ],
    );
    world.ticket("never", &[]);
    let folio = world.agent("Folio");
    world.assign(&now, &folio);

    use FieldTest as Is;
    assert_eq!(world.matching(&day, &[(Is::ThisWeek, "1")]), ["now"]);
    assert_eq!(world.matching(&day, &[(Is::NextWeek, "1")]), ["next"]);
    // Else they start on Sunday, so next Monday is this week's on a Sunday.
    let sunday = today.weekday() == chrono::Weekday::Sun;
    assert_eq!(
        world
            .matching(&day, &[(Is::ThisWeek, "")])
            .contains(&"next".to_owned()),
        sunday
    );
    let month = world.matching(&day, &[(Is::ThisMonth, "")]);
    assert_eq!(
        month.contains(&"next".to_owned()),
        (monday + Days::new(7)).month() == today.month()
    );
    let split = (monday + Days::new(7)).to_string();
    assert_eq!(world.matching(&day, &[(Is::Before, &split)]), ["now"]);
    assert_eq!(
        world.matching(&day, &[(Is::After, &monday.to_string())]),
        ["next", "now"]
    );
    assert_eq!(world.matching(&day, &[(Is::Empty, "")]), ["never"]);
    // Choices are any of; two bounds make a range.
    assert_eq!(
        world.matching(&channel, &[(Is::Equals, &print), (Is::Empty, "")]),
        ["never", "now"]
    );
    assert_eq!(world.matching(&channel, &[(Is::Equals, &blog)]), ["next"]);
    assert_eq!(
        world.matching(&words, &[(Is::AtLeast, "100"), (Is::AtMost, "200")]),
        ["now"]
    );
    assert_eq!(
        world.matching(&headline, &[(Is::Contains, "cafe")]),
        ["now"]
    );
    assert_eq!(world.matching(&cleared, &[(Is::Equals, "true")]), ["now"]);
    assert_eq!(
        world.matching(&cleared, &[(Is::Equals, "false")]),
        ["never", "next"]
    );
    assert_eq!(world.matching("agent", &[(Is::Equals, &folio)]), ["now"]);
    assert_eq!(
        world.matching("agent", &[(Is::Empty, "")]),
        ["never", "next"]
    );

    // The words the command line takes.
    let mut filter = world.filter();
    let workspace = &world.workspace;
    workspace
        .filter_field(&mut filter, "publish date", "before 2999-01-01")
        .unwrap();
    workspace
        .filter_field(&mut filter, "channel", "print")
        .unwrap();
    workspace
        .filter_assigned_agent(&mut filter, Some("@folio"))
        .unwrap();
    workspace.sort_tickets(&mut filter, "Words", false).unwrap();
    assert_eq!(world.rows(&filter).len(), 1);
    assert!(
        workspace
            .filter_field(&mut filter, "Channel", "Radio")
            .is_err()
    );
    assert!(workspace.filter_field(&mut filter, "Reach", "1").is_err());
}

#[test]
fn a_filter_or_order_that_no_longer_applies_hides_nothing() {
    let mut world = world();
    let channel = world.field("Channel", FieldType::Single);
    let words = world.field("Words", FieldType::Number);
    let blog = world.option("Channel", "Blog");
    world.ticket("one", &[("Channel", json!("Blog")), ("Words", json!(1))]);
    world.ticket("two", &[]);

    // A deleted option.
    world
        .workspace
        .delete_field_option(&world.project, "Channel", "Blog")
        .unwrap();
    assert_eq!(
        world.matching(&channel, &[(FieldTest::Equals, &blog)]),
        ["one", "two"]
    );
    // A deleted field.
    world
        .workspace
        .delete_project_field(&world.project, "Words")
        .unwrap();
    assert_eq!(
        world.matching(&words, &[(FieldTest::AtLeast, "1")]),
        ["one", "two"]
    );
    assert_eq!(titles(&world.sorted(&words, false)), ["two", "one"]);
    assert_eq!(world.sorted(&words, false)[1].1, None);
    // A field the chosen Project does not use.
    let other = tempfile::tempdir().unwrap();
    let elsewhere = world
        .workspace
        .create_project("Studio", other.path().to_str().unwrap())
        .unwrap()
        .id;
    let filter = TicketFilter {
        project: Some(elsewhere.clone()),
        fields: vec![TicketFieldFilter {
            field: channel,
            conditions: vec![TicketFieldCondition {
                is: FieldTest::Equals,
                value: blog,
            }],
        }],
        ..TicketFilter::default()
    };
    world
        .workspace
        .create_ticket_with_fields("three", Some(&elsewhere), None, BTreeMap::new())
        .unwrap();
    assert_eq!(world.rows(&filter).len(), 1);
}

#[test]
fn a_sorted_list_keeps_its_status_groups() {
    let mut world = world();
    let words = world.field("Words", FieldType::Number);
    world.ticket("todo 1", &[("Words", json!(1))]);
    let doing = world.ticket("doing", &[("Words", json!(5))]);
    world.ticket("todo 2", &[("Words", json!(2))]);
    world
        .workspace
        .change_ticket(
            &doing,
            TicketPatch {
                status: Some(Status::InProgress),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    let filter = TicketFilter {
        order: TicketOrder::Workflow,
        sort: Some(TicketSort {
            by: words,
            descending: true,
        }),
        ..world.filter()
    };
    let found: Vec<String> = world
        .rows(&filter)
        .into_iter()
        .map(|row| row.title)
        .collect();
    assert_eq!(found, ["doing", "todo 2", "todo 1"]);
}

#[test]
fn a_day_that_is_not_one_filters_nothing() {
    let mut world = world();
    let day = world.field("Publish date", FieldType::Date);
    world.ticket("one", &[("Publish date", json!("2026-12-04"))]);
    world.ticket("two", &[]);
    assert_eq!(
        world.matching(&day, &[(FieldTest::Before, "tomorrow")]),
        ["one", "two"]
    );
}

#[test]
fn one_agent_is_one_filter_across_projects_and_after_it_is_removed() {
    let mut world = world();
    let other = tempfile::tempdir().unwrap();
    let elsewhere = world
        .workspace
        .create_project("Studio", other.path().to_str().unwrap())
        .unwrap()
        .id;
    for project in [world.project.clone(), elsewhere.clone()] {
        world
            .workspace
            .add_project_field(&project, "Agent", FieldType::Agent, false, &[], None)
            .unwrap();
    }
    let folio = world.agent("Folio");
    let here = world.ticket("here", &[]);
    let there = world
        .workspace
        .create_ticket_in_project("there", Some(&elsewhere))
        .unwrap()
        .reference;
    world.ticket("nobody", &[]);
    world.assign(&here, &folio);
    world.assign(&there, &folio);

    let titles = |world: &World, filter: &TicketFilter| -> HashSet<String> {
        world
            .rows(filter)
            .into_iter()
            .map(|row| row.title)
            .collect()
    };
    let assigned = HashSet::from(["here".to_owned(), "there".to_owned()]);
    let everywhere = || TicketFilter {
        limit: 100,
        ..TicketFilter::default()
    };
    let mut filter = everywhere();
    world
        .workspace
        .filter_field(&mut filter, "Agent", "Folio")
        .unwrap();
    assert_eq!(titles(&world, &filter), assigned);
    let mut empty = everywhere();
    world
        .workspace
        .filter_empty_field(&mut empty, "Agent")
        .unwrap();
    assert_eq!(titles(&world, &empty), HashSet::from(["nobody".to_owned()]));

    world.workspace.delete_automation_agent(&folio).unwrap();
    for name in ["folio", "@folio", folio.as_str()] {
        let mut filter = everywhere();
        world
            .workspace
            .filter_assigned_agent(&mut filter, Some(name))
            .unwrap();
        assert_eq!(titles(&world, &filter), assigned, "{name}");
    }
    let mut unknown = everywhere();
    assert!(
        world
            .workspace
            .filter_assigned_agent(&mut unknown, Some("Nobody"))
            .is_err()
    );
}

#[test]
fn a_saved_filter_on_a_deleted_unassigned_agent_leaves_all_tickets_visible() {
    let mut world = world();
    let folio = world.agent("Folio");
    let assigned = world.ticket("Assigned", &[]);
    world.assign(&assigned, &folio);
    world.ticket("Unassigned", &[]);
    let mut filter = TicketFilter::default();
    world
        .workspace
        .filter_assigned_agent(&mut filter, Some(&folio))
        .unwrap();
    world.workspace.delete_automation_agent(&folio).unwrap();
    assert_eq!(
        world.rows(&filter).len(),
        1,
        "the removed Agent is still assigned"
    );
    let retained = world
        .workspace
        .held_agent_filter_choices(std::slice::from_ref(&folio))
        .unwrap();
    assert_eq!(retained[0].name, "Folio");
    assert!(!retained[0].available);
    world
        .workspace
        .change_ticket(
            &assigned,
            TicketPatch {
                assigned_agent: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        world.rows(&filter).len(),
        2,
        "the saved filter has no remaining option"
    );
    assert!(
        world
            .workspace
            .held_agent_filter_choices(&[folio])
            .unwrap()
            .is_empty()
    );
}

//! The Documents view that opens first: the Documents of work still going on, grouped by Plan
//! (GLOSSARY.md, Current work), Workspace instructions, and counts for the two closed groups.

use crate::documents::{DocumentSummary, summary_columns, summary_from_row};
use crate::{Error, LibraryTagFilter, TagCollection, Workspace};
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The Plan a group is named for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentWorkPlan {
    pub id: String,
    pub name: String,
}

/// One Plan's current Documents, its spec first, then the most recently updated. A group
/// without a Plan holds the Documents of open tickets that have no Active Plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentWorkGroup {
    pub plan: Option<CurrentWorkPlan>,
    pub documents: Vec<DocumentSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentWork {
    /// Active Plans by their most recently updated Document, then the group without a Plan.
    pub groups: Vec<CurrentWorkGroup>,
    /// Live workflow guides and topic instructions, after the open-ticket group.
    #[serde(default)]
    pub instructions: Vec<DocumentSummary>,
    /// Documents linked to a Plan or ticket, none of them an Active Plan or an open ticket.
    pub finished: u32,
    /// Documents with no Plan and no ticket (tickets in Trash do not count).
    pub unlinked: u32,
    /// Documents in Trash matching the active filter.
    pub trashed: u32,
}

/// Every live ordinary Document with where it belongs, plus live topic instruction Documents of
/// archived Projects (which move out of Current work › Instructions into Finished work).
/// A ticket links an ordinary Document when it mentions or attaches it (the same links a list row
/// shows), and is open in Todo, In progress or In review.
/// `?1` includes Activity details, as in every other browsing read.
const CLASSIFIED: &str = "SELECT d.id AS id, d.updated_at AS updated_at,
    CASE WHEN d.role IS NULL THEN (SELECT id FROM (SELECT p.id AS id, p.name AS name, coalesce(p.spec_document_id = d.id, 0) AS spec FROM plan_documents pd JOIN plans p ON p.id = pd.plan_id WHERE pd.document_id = d.id AND p.archived = 0) ORDER BY spec DESC, name, id LIMIT 1) END AS own_plan,
    CASE WHEN d.role IS NULL THEN (SELECT p.id {LINKED_TICKETS} CROSS JOIN plans p ON p.id = t.plan_id WHERE t.trashed = 0 AND t.status IN ({OPEN}) AND p.archived = 0 ORDER BY p.name, p.id LIMIT 1) END AS ticket_plan,
    CASE WHEN d.role IS NULL THEN EXISTS (SELECT 1 {LINKED_TICKETS} WHERE t.trashed = 0 AND t.status IN ({OPEN})) ELSE 0 END AS open_ticket,
    CASE WHEN d.role IS NULL THEN (EXISTS (SELECT 1 FROM plan_documents pd WHERE pd.document_id = d.id) OR EXISTS (SELECT 1 {LINKED_TICKETS} WHERE t.trashed = 0)) ELSE 1 END AS linked
    FROM documents d WHERE d.trashed = 0 AND ((d.role IS NULL AND (?1 OR COALESCE(d.originating_activity_id, d.originating_plan_update_id) IS NULL OR d.kept = 1)) OR (d.role IS NOT NULL AND d.project_id IS NOT NULL AND EXISTS (SELECT 1 FROM projects p WHERE p.id = d.project_id AND p.archived = 1)))";

fn classified() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        CLASSIFIED
            .replace(
                "{LINKED_TICKETS}",
                &crate::document_links::document_linked_tickets_from("d.id", "t"),
            )
            .replace("{OPEN}", crate::documents::OPEN_TICKET_STATUSES)
    })
}

impl Workspace {
    /// The Documents of Active Plans and open tickets, grouped, then Workspace instructions.
    /// Includes the sizes of Finished work and of the Documents with no Plan or ticket. Read those with
    /// [`finished_documents_page`](Self::finished_documents_page) and
    /// [`unlinked_documents_page`](Self::unlinked_documents_page).
    pub fn current_work(&self, include_support: bool) -> Result<CurrentWork, Error> {
        self.current_work_filtered(include_support, &LibraryTagFilter::default())
    }

    pub fn current_work_filtered(
        &self,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<CurrentWork, Error> {
        self.read(|_| {
            let mut values = vec![include_support.into()];
            let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
            let classified = classified();
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT id, updated_at, coalesce(own_plan, ticket_plan), open_ticket OR own_plan IS NOT NULL, linked FROM ({classified}{tags})"
            ))?;
            let mut current: Vec<(String, String, Option<String>)> = Vec::new();
            let (mut finished, mut unlinked) = (0u32, 0u32);
            for row in statement.query_map(params_from_iter(values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            })? {
                let (id, updated_at, plan, is_current, linked) = row?;
                if is_current {
                    current.push((id, updated_at, plan));
                } else if linked {
                    finished += 1;
                } else {
                    unlinked += 1;
                }
            }
            let mut trash_values = Vec::new();
            let trash_tags = filter.conditions(TagCollection::Documents, "d", &mut trash_values)?;
            let trashed: u32 = self
                .connection
                .prepare_cached(&format!(
                    "SELECT count(*) FROM documents d WHERE d.trashed = 1{trash_tags}"
                ))?
                .query_row(params_from_iter(trash_values), |row| row.get(0))?;
            let mut plans: HashMap<String, (CurrentWorkPlan, Option<String>)> = HashMap::new();
            let mut statement = self.connection.prepare_cached(
                "SELECT id, name, spec_document_id FROM plans WHERE archived = 0",
            )?;
            for row in statement.query_map([], |row| {
                Ok((
                    CurrentWorkPlan {
                        id: row.get(0)?,
                        name: row.get(1)?,
                    },
                    row.get::<_, Option<String>>(2)?,
                ))
            })? {
                let (plan, spec) = row?;
                plans.insert(plan.id.clone(), (plan, spec));
            }
            let ids = serde_json::to_string(
                &current.iter().map(|(id, ..)| id.as_str()).collect::<Vec<_>>(),
            )?;
            let columns = summary_columns();
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {columns} FROM documents d WHERE d.id IN (SELECT value FROM json_each(?1))"
            ))?;
            let mut summaries: HashMap<String, DocumentSummary> = HashMap::new();
            for summary in statement.query_map([ids], |row| summary_from_row(row, None))? {
                let summary = summary?;
                summaries.insert(summary.id.clone(), summary);
            }
            // (plan id, spec, updated_at, summary); a group with no Plan has a None id.
            let mut grouped: HashMap<Option<String>, Vec<(bool, String, DocumentSummary)>> =
                HashMap::new();
            for (id, updated_at, plan) in current {
                let Some(summary) = summaries.remove(&id) else {
                    continue;
                };
                let spec = plan
                    .as_ref()
                    .and_then(|plan| plans.get(plan))
                    .is_some_and(|(_, spec)| spec.as_deref() == Some(id.as_str()));
                grouped
                    .entry(plan)
                    .or_default()
                    .push((spec, updated_at, summary));
            }
            let mut groups: Vec<(String, CurrentWorkGroup)> = grouped
                .into_iter()
                .map(|(plan, mut documents)| {
                    documents.sort_by(|a, b| {
                        b.0.cmp(&a.0)
                            .then_with(|| b.1.cmp(&a.1))
                            .then_with(|| a.2.id.cmp(&b.2.id))
                    });
                    let newest = documents.iter().map(|d| d.1.clone()).max().unwrap_or_default();
                    (
                        newest,
                        CurrentWorkGroup {
                            plan: plan
                                .and_then(|plan| plans.get(&plan))
                                .map(|(plan, _)| plan.clone()),
                            documents: documents.into_iter().map(|d| d.2).collect(),
                        },
                    )
                })
                .collect();
            groups.sort_by(|(a_newest, a), (b_newest, b)| {
                a.plan
                    .is_none()
                    .cmp(&b.plan.is_none())
                    .then_with(|| b_newest.cmp(a_newest))
                    .then_with(|| {
                        a.plan
                            .as_ref()
                            .map(|p| (&p.name, &p.id))
                            .cmp(&b.plan.as_ref().map(|p| (&p.name, &p.id)))
                    })
            });
            let mut values = Vec::new();
            let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {columns} FROM documents d
                 LEFT JOIN projects p ON p.id = d.project_id
                 WHERE d.trashed = 0 AND d.role IS NOT NULL AND (d.project_id IS NULL OR p.archived = 0){tags}
                 ORDER BY d.project_id IS NOT NULL ASC, d.role = 'workflow_guide' DESC, lower(coalesce(p.name, '')) ASC, d.updated_at DESC, d.id ASC"
            ))?;
            let instructions = statement
                .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
                .collect::<Result<_, _>>()?;
            Ok(CurrentWork {
                groups: groups.into_iter().map(|(_, group)| group).collect(),
                instructions,
                finished,
                unlinked,
                trashed,
            })
        })
    }

    /// Finished work: ordinary linked Documents with no Active Plan or open ticket,
    /// most recently updated first.
    pub fn finished_documents_page(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.finished_documents_filtered(
            limit,
            offset,
            include_support,
            &LibraryTagFilter::default(),
        )
    }

    pub fn finished_documents_filtered(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.classified_page(
            "open_ticket = 0 AND own_plan IS NULL AND linked = 1",
            limit,
            offset,
            include_support,
            filter,
        )
    }

    /// Ordinary Documents with no Plan and no ticket, most recently updated first.
    pub fn unlinked_documents_page(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.unlinked_documents_filtered(
            limit,
            offset,
            include_support,
            &LibraryTagFilter::default(),
        )
    }

    pub fn unlinked_documents_filtered(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.classified_page("linked = 0", limit, offset, include_support, filter)
    }

    fn classified_page(
        &self,
        condition: &str,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let mut values = vec![include_support.into(), limit.min(100).into(), offset.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let classified = classified();
        let columns = summary_columns();
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH page AS (
                SELECT c.id AS doc_id, c.updated_at AS doc_updated_at
                FROM ({classified}{tags}) c
                WHERE {condition}
                ORDER BY c.updated_at DESC, c.id LIMIT ?2 OFFSET ?3
             )
             SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
             ORDER BY page.doc_updated_at DESC, page.doc_id"
        ))?;
        Ok(statement
            .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
            .collect::<Result<_, _>>()?)
    }

    /// Every live Document by title, one bounded page at a time. Activity details are
    /// included only when asked for or kept.
    pub fn documents_by_title_page(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.documents_by_title_filtered(
            limit,
            offset,
            include_support,
            &LibraryTagFilter::default(),
        )
    }

    pub fn documents_by_title_filtered(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let mut values = vec![limit.min(100).into(), offset.into(), include_support.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let columns = summary_columns();
        let heading = crate::documents::HEADING;
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH page AS (
                SELECT d.id AS doc_id, lower({heading}) AS doc_title
                FROM documents d
                WHERE d.trashed = 0 AND (?3 OR COALESCE(d.originating_activity_id, d.originating_plan_update_id) IS NULL OR d.kept = 1){tags}
                ORDER BY doc_title, d.id LIMIT ?1 OFFSET ?2
             )
             SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
             ORDER BY page.doc_title, page.doc_id"
        ))?;
        Ok(statement
            .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
            .collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        InstructionTopic, LibraryTagFilter, WriteRequest, WriteResult,
        document_links::query_plan_tests::{
            FORBIDDEN_LINK_PLAN_DETAILS, PLANS_PK_SEARCH, QueryPlanReport, inspect_query_plans,
            seed_query_plan_fixture,
        },
    };

    #[test]
    fn current_work_and_classified_pages_use_target_first_document_links() {
        let mut fixture = seed_query_plan_fixture();
        let WriteResult::Document(_) = fixture
            .workspace
            .write(
                None,
                WriteRequest::CreateTopicInstructions {
                    topic: InstructionTopic::Documents,
                },
            )
            .unwrap()
        else {
            panic!("expected topic instruction document");
        };
        fixture
            .workspace
            .set_document_tag(&fixture.open_doc_id, "focus", true)
            .unwrap();

        let (work, work_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.current_work(false)).unwrap();
        assert_eq!(work.groups.len(), 1);
        assert_eq!(work.instructions.len(), 1);
        assert_eq!(work.finished, 11);
        assert_eq!(work.unlinked, 1);
        assert_current_work_plans("current_work", &work_plan);

        let filter = LibraryTagFilter {
            tags: vec!["focus".into()],
            ..Default::default()
        };
        let (filtered_work, filtered_work_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.current_work_filtered(false, &filter)
        })
        .unwrap();
        assert_eq!(filtered_work.groups.len(), 1);
        assert_current_work_plans("current_work_filtered", &filtered_work_plan);

        let (finished_rows, finished_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.finished_documents_page(50, 0, false)
        })
        .unwrap();
        assert_eq!(finished_rows.len(), 11);
        assert!(
            finished_rows
                .iter()
                .any(|row| row.id == fixture.finished_doc_id)
        );
        assert_classified_page_plan("finished_documents_page", &finished_plan, 3, true);

        let (unlinked_rows, unlinked_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.unlinked_documents_page(50, 0, false)
        })
        .unwrap();
        assert_eq!(unlinked_rows.len(), 1);
        assert_eq!(unlinked_rows[0].id, fixture.unlinked_doc_id);
        assert_classified_page_plan("unlinked_documents_page", &unlinked_plan, 2, false);

        let (by_title_rows, by_title_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.documents_by_title_page(50, 0, false)
        })
        .unwrap();
        assert!(!by_title_rows.is_empty());
        by_title_plan.assert_target_first_document_tickets_plan("documents_by_title_page", |sql| {
            sql.contains("ORDER BY page.doc_title")
        });
    }

    fn assert_current_work_plans(label: &str, report: &QueryPlanReport) {
        assert_eq!(
            report.statement_count(),
            5,
            "expected all 5 current_work SELECTs (classifier, trash count, active plans, hydration, instructions)"
        );
        report.assert_sql_absent("numeric_mentions");
        for forbidden in FORBIDDEN_LINK_PLAN_DETAILS {
            report.assert_detail_absent_in_both_phases(forbidden);
        }
        report.assert_no_ticket_scan(label, |_| true);
        report.assert_target_first_branches(
            &format!("{label} CLASSIFIED"),
            |sql| sql.contains("open_ticket"),
            3,
        );
        report.assert_matching_statements(
            &format!("{label} CLASSIFIED plans"),
            |sql| sql.contains("open_ticket"),
            &[PLANS_PK_SEARCH],
            &[],
            &[],
        );
        report.assert_target_first_document_tickets_plan(&format!("{label} hydration"), |sql| {
            sql.contains("FROM documents d WHERE d.id IN (SELECT value FROM json_each")
        });
        report.assert_target_first_document_tickets_plan(&format!("{label} instructions"), |sql| {
            sql.contains("d.role IS NOT NULL")
        });
    }

    fn assert_classified_page_plan(
        label: &str,
        report: &QueryPlanReport,
        min_branches: usize,
        require_plan_lookup: bool,
    ) {
        report.assert_target_first_branches(label, |sql| sql.contains("open_ticket"), min_branches);
        let required: &[&str] = if require_plan_lookup {
            &[PLANS_PK_SEARCH]
        } else {
            &[]
        };
        report.assert_matching_statements(
            label,
            |sql| sql.contains("open_ticket"),
            required,
            &[],
            &[],
        );
    }
}

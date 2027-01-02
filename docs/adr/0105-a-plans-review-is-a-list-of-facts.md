# ADR 0105: A Plan's review is a list of facts

**Status:** Accepted

A Plan is reviewed ticket by ticket, or once at the end. The choice, each report and each acceptance are facts: added with a time, never changed. How a Plan is reviewed now is the newest choice nobody took back. Undo adds a fact that names the one it takes back.

Each fact is stored in `plan_review_facts` and synced as a record of its own in `plan_reviews/`, so two computers never have a conflict to settle, and the Plan's file stays readable for older versions, which never list that folder. "Changed after you accepted" is compared when it is shown and never stored.

Rejected: columns on the Plan, which two computers overwrite and an older ticketd would have to carry; Plan events in the Plan's file, which an older ticketd cannot read.

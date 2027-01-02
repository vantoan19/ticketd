# ADR 0106: A report belongs to the tickets it saw

**Status:** Accepted

A Plan report records each of the Plan's tickets with its visit (ADR 0095), and every commit, pull request change, File version and Artifact version linked on them. It counts, and can be accepted, only while the Plan holds exactly those tickets at those visits and none is open. A visit has the same ID on every computer, so both computers of a person agree.

A ticket that opens and closes again needs a new report. Undo, which returns to the earlier visit, brings the old report back.

A passed check takes a ticket past a person's review in a Plan reviewed once only when nothing newer was linked since the check's visit began. Only a person chooses how a Plan is reviewed and accepts its result, and only a person puts an existing ticket into a Plan reviewed once.

Rejected: the time of the last change, because clocks differ; the ticket that closed last, which can make a report about old work count again.

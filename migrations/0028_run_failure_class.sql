-- The failure class of a run: why the work stopped, in a form an operator can act on.
--
-- The class is stored next to the free-form error message. The message says what happened;
-- the class says what kind of thing it was, and the rule that produced the class is
-- published with the taxonomy.
ALTER TABLE runs ADD COLUMN failure_class TEXT;

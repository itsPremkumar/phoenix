-- The company OS: durable multi-tenant organizations indexed over real subsystems.
--
-- A company is not a sandbox world of its own tables. Its employees *are* bot profiles,
-- its projects *are* project rows, and its work items *are* Kanban cards; the company
-- rows index those, they do not replace them. Every figure the company records carries
-- a measurement basis, so a number that is a budget can never quietly be read as an
-- actual and presented to the operator as one.

CREATE TABLE IF NOT EXISTS companies (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL,
    -- A short charter the company operates under.
    charter TEXT NOT NULL DEFAULT '',
    -- active | archived
    state TEXT NOT NULL DEFAULT 'active',
    owner_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    archived_at TEXT
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_companies_slug ON companies(slug);
CREATE INDEX IF NOT EXISTS idx_companies_owner ON companies(owner_id, created_at);

-- The departments the company organizes its work by. They are labels over the roster,
-- not subsystems of their own.
CREATE TABLE IF NOT EXISTS company_departments (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    mandate TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (company_id, name)
);

-- The roster. An employee is a bot profile the company has hired; the company row
-- records the relationship (department, role, state), never the profile itself.
CREATE TABLE IF NOT EXISTS company_employees (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    department_id TEXT REFERENCES company_departments(id) ON DELETE SET NULL,
    -- The employee's role in the company, e.g. engineer, analyst, reviewer.
    role TEXT NOT NULL DEFAULT 'worker',
    -- hired | paused | departed
    state TEXT NOT NULL DEFAULT 'hired',
    hired_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (company_id, bot_id)
);

CREATE INDEX IF NOT EXISTS idx_company_employees_company
    ON company_employees(company_id, state);

-- The company's work: projects are project rows the company has claimed, so the
-- company table records the link and what it is for.
CREATE TABLE IF NOT EXISTS company_projects (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    -- The employee who leads the project within the company.
    lead_employee_id TEXT REFERENCES company_employees(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (company_id, project_id)
);

CREATE INDEX IF NOT EXISTS idx_company_projects_company
    ON company_projects(company_id, project_id);

-- A figure the company records. Every figure carries its MeasurementBasis: a number
-- recorded as `budgeted` is never allowed to be read back as `actual`.
CREATE TABLE IF NOT EXISTS company_figures (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    -- What the figure counts, e.g. committed_reviews, sprint_velocity.
    metric TEXT NOT NULL,
    -- actual | budgeted | projected | quote
    basis TEXT NOT NULL,
    -- The value, in the metric's own unit.
    value INTEGER NOT NULL,
    -- The unit, e.g. tokens, usd, count.
    unit TEXT NOT NULL DEFAULT 'count',
    -- Who recorded the figure, or the batch that did.
    recorded_by TEXT NOT NULL DEFAULT 'system',
    recorded_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_company_figures_company
    ON company_figures(company_id, metric, basis, recorded_at);

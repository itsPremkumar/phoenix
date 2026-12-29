export interface CompanyOptionItem {
  company_id: string;
  name: string;
}

export interface ProjectOptionItem {
  id: string;
  name: string;
}

export interface BotOptionItem {
  name: string;
  display_name: string;
}

export function CompanyOptionItems(props: { companies: readonly CompanyOptionItem[] }) {
  return props.companies.map((company) => (
    <option key={company.company_id} value={company.company_id}>
      {company.name || company.company_id} · {company.company_id}
    </option>
  ));
}

export function ProjectOptionItems(props: { projects: readonly ProjectOptionItem[] }) {
  return props.projects.map((project) => (
    <option key={project.id} value={project.id}>
      {project.name} · {project.id}
    </option>
  ));
}

export function BotOptionItems(props: { bots: readonly BotOptionItem[] }) {
  return props.bots.map((bot) => (
    <option key={bot.name} value={bot.name}>
      {bot.display_name}
    </option>
  ));
}

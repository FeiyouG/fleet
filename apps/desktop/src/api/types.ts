// The server's types come from its OpenAPI document (openapi/fleet.json), generated into
// ./generated.ts by fleet-core: one contract for every client. Only what the window adds
// (list names, its own view settings) is written here.
// Keys are stable strings: `agent:<id>` for an agent of a task (`agent:<machine>:<pid>` for
// one fleet did not start), `pane:<machine>:<target>`, `wt:<machine>:<path>`,
// `<source>!<id>`, `<profile>:<id>`, `task:<id>`, `ws:<id>`, `term:<id>`, `project:<name>`.
import type * as G from "./generated";

export type {
  Activity,
  AddrClosePlan,
  AddressRef,
  AgentAdd as AgentAddReq,
  AgentItem,
  AgentView,
  Ci,
  ClosePlanView,
  Comment,
  ConfigInfo,
  Created,
  FileChange,
  FileDiff,
  GcPlanView,
  GcVerdict,
  Job,
  MachineItem,
  MachineState,
  Message,
  Meta,
  NewTask as NewTaskReq,
  Overall,
  PaneItem,
  ProjectItem,
  ReviewDetail,
  ReviewItem,
  ReviewRow,
  ReviewStatus,
  TaskItem,
  TaskState,
  TerminalItem,
  Thread,
  WorkspaceItem,
  WorktreeItem,
} from "./generated";

export interface Lists {
  meta: G.Meta;
  agents: G.AgentItem[];
  panes: G.PaneItem[];
  worktrees: G.WorktreeItem[];
  reviews: G.ReviewItem[];
  machines: G.MachineItem[];
  tasks: G.TaskItem[];
  workspaces: G.WorkspaceItem[];
  terminals: G.TerminalItem[];
  projects: G.ProjectItem[];
}

export type ListName = keyof Lists;

export const LIST_NAMES: ListName[] = [
  "meta",
  "agents",
  "panes",
  "worktrees",
  "reviews",
  "machines",
  "tasks",
  "workspaces",
  "terminals",
  "projects",
];

// The window's own view settings (crates/fleet-core/src/views.rs; spec: views,
// "Client-owned view settings"). Project order and pins come from the `projects` list.
export type Group = "project" | "status" | "machine" | "none";
export type Sort = "status" | "updated" | "created" | "name";
export type StatusFilter = "needs_you" | "working" | "idle" | "ready" | "failed" | "merged";
export interface ViewPrefs {
  group: Group;
  sort: Sort;
  status: StatusFilter | null;
  collapsed: string[];
}
export interface Views {
  tasks: ViewPrefs;
  agents: ViewPrefs;
  worktrees: ViewPrefs;
  reviews: ViewPrefs;
  machines: ViewPrefs;
  projects: { order: string[]; pinned: string[] };
}
/** The views, Tasks first (spec: task-ui, "Tasks first"). */
export type ViewName = "tasks" | "agents" | "machines" | "reviews";


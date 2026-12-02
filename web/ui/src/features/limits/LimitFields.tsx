import { Input, Select } from "../../components/Field";
import type { EffectiveLimit } from "../../lib/live/protocol";
import { actionLabels, type DraftProblems, type LimitAction, type LimitDraft, sourceText } from "../../lib/limits";
import * as format from "../../lib/table/format";
import "./limits.css";

/** What empty fields fall back to; null at the global level, where empty means no limit. */
export interface Inherited {
  ratio?: EffectiveLimit;
  seeding?: EffectiveLimit;
  inactive?: EffectiveLimit;
  action: { value: LimitAction; from: string };
  label?: string;
}

function inheritText(kind: "ratio" | "span", limit: EffectiveLimit | undefined, label?: string): string {
  if (!limit) return "Inherit: none";
  const value = limit.value === -1 ? "none" : kind === "ratio" ? limit.value.toFixed(2) : format.eta(limit.value * 60, false);
  return `Inherit: ${value} (${sourceText(limit.from, label)})`;
}

/** Ratio, seeding time, inactive time and action, for one level of share limits. */
export function LimitFields(props: {
  draft: LimitDraft;
  problems: DraftProblems;
  inherited: Inherited | null;
  /** Hides the ratio (the global ratio is rtorrent's ratio group). */
  noRatio?: boolean;
  onChange: (draft: LimitDraft) => void;
}) {
  const set = (change: Partial<LimitDraft>) => props.onChange({ ...props.draft, ...change });
  const empty = (kind: "ratio" | "span", limit?: EffectiveLimit) =>
    props.inherited ? inheritText(kind, limit, props.inherited.label) : "No limit";
  return (
    <div class="limit-fields">
      {!props.noRatio && (
        <Input label="Ratio limit" value={props.draft.ratio} placeholder={empty("ratio", props.inherited?.ratio)}
          invalid={props.problems.ratio} onInput={(ratio) => set({ ratio })} />
      )}
      <Input label="Seeding time limit" value={props.draft.seeding} placeholder={empty("span", props.inherited?.seeding)}
        invalid={props.problems.seeding} onInput={(seeding) => set({ seeding })} />
      <Input label="Inactive seeding limit" value={props.draft.inactive} placeholder={empty("span", props.inherited?.inactive)}
        invalid={props.problems.inactive} onInput={(inactive) => set({ inactive })} />
      <Select label="When a limit is reached" value={props.draft.action}
        options={[
          {
            value: "",
            label: props.inherited ? `Inherit: ${actionLabels[props.inherited.action.value]} (${sourceText(props.inherited.action.from, props.inherited.label)})` : "Stop (default)",
          },
          ...(Object.keys(actionLabels) as LimitAction[]).map((value) => ({ value, label: actionLabels[value] })),
        ]}
        onChange={(action) => set({ action: action as LimitAction | "" })} />
      <p class="settings-hint limit-help">Times such as 90m, 36h or 3d. Leave a field empty to {props.inherited ? "inherit it" : "set no limit"}; “none” {props.inherited ? "overrides an inherited limit" : "is the same as empty"}.</p>
    </div>
  );
}

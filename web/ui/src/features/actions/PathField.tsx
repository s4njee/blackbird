import { createSignal, createUniqueId, For, onSettled } from "solid-js";
import { api } from "../../lib/api";
import type { CompletePath } from "../../lib/live/protocol";

/**
 * A folder field that suggests directories from /fs/complete as you type.
 * Suggestions only cover the download roots; without them the field is a
 * plain text box.
 */
export function PathField(props: {
  label: string;
  value: string;
  hint?: string;
  invalid?: string;
  autofocus?: boolean;
  onInput: (value: string) => void;
}) {
  const id = createUniqueId();
  const [options, setOptions] = createSignal<string[]>([], { ownedWrite: true });
  let timer: ReturnType<typeof setTimeout> | undefined;
  let asked = "";
  const suggest = (value: string) => {
    clearTimeout(timer);
    if (!value.startsWith("/")) return setOptions([]);
    timer = setTimeout(() => {
      asked = value;
      api<CompletePath>(`fs/complete?path=${encodeURIComponent(value)}`)
        .then((r) => asked === value && setOptions(r.paths))
        .catch(() => setOptions([]));
    }, 150);
  };
  onSettled(() => {
    suggest(props.value);
    return () => clearTimeout(timer);
  });
  return (
    <div class="field">
      <label for={id} class="field-label">
        {props.label}
      </label>
      <div class={["input", "input-tall", { "input-invalid": !!props.invalid }]}>
        <input
          id={id}
          type="text"
          list={`${id}-paths`}
          value={props.value}
          spellcheck={false}
          autocomplete="off"
          autofocus={props.autofocus}
          aria-invalid={props.invalid ? "true" : undefined}
          aria-describedby={props.invalid || props.hint ? `${id}-note` : undefined}
          onInput={(e) => {
            props.onInput(e.currentTarget.value);
            suggest(e.currentTarget.value);
          }}
        />
      </div>
      <datalist id={`${id}-paths`}>
        <For each={options()}>{(path) => <option value={path} />}</For>
      </datalist>
      {(props.invalid || props.hint) && (
        <span id={`${id}-note`} class={props.invalid ? "field-error" : "field-hint"}>
          {props.invalid || props.hint}
        </span>
      )}
    </div>
  );
}

/** A path the server will accept: absolute, no control characters. */
export function pathProblem(path: string): string | undefined {
  if (!path.trim()) return "Enter a folder";
  if (!path.startsWith("/")) return "Use an absolute path, starting with /";
  if (/[\0\n\r]/.test(path)) return "The path has control characters";
  return undefined;
}

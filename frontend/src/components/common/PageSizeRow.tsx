import { SettingsRow } from "@/components/patterns";
import { inputCls } from "@/components/ui";

const PAGE_SIZE_OPTIONS = [25, 50, 100, 250, 500] as const;

/** Shared bounded-list page-size control used by ledger panels. */
export function PageSizeRow(props: {
  value: number;
  onChange: (value: number) => void;
  ariaLabel: string;
}) {
  return (
    <SettingsRow
      label="Page size"
      description="The list is bounded by this limit, not by the ledger's total."
    >
      <select
        className={`${inputCls} w-28`}
        value={String(props.value)}
        onChange={(event) => props.onChange(Number(event.target.value))}
        aria-label={props.ariaLabel}
      >
        {PAGE_SIZE_OPTIONS.map((value) => (
          <option key={value} value={value}>
            {value}
          </option>
        ))}
      </select>
    </SettingsRow>
  );
}

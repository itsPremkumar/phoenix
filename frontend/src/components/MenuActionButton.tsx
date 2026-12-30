import type { ComponentType, SVGProps } from "react";
import { MENU_ACTION_BUTTON_CLASS } from "@/components/floatingMenuShared";

type IconType = ComponentType<SVGProps<SVGSVGElement>>;

type Props = {
  icon: IconType;
  busy: boolean;
  busyIconClassName?: string;
  busyLabel: string;
  label: string;
  onClick: () => void;
  disabled?: boolean;
};

/** Shared action-row button used by the composer's portalled menus. */
export function MenuActionButton({
  icon: Icon,
  busy,
  busyIconClassName = "animate-spin",
  busyLabel,
  label,
  onClick,
  disabled,
}: Props) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled ?? busy}
      className={MENU_ACTION_BUTTON_CLASS}
    >
      <Icon className={`size-3 ${busy ? busyIconClassName : ""}`} aria-hidden="true" />
      {busy ? busyLabel : label}
    </button>
  );
}

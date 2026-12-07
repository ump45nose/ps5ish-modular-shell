import type { ReactNode } from "react";
import { AlertTriangle, ChevronRight, ExternalLink, Lock } from "lucide-react";
import { OptionValue, type OptionSpec } from "./Options";

export type RowKind = "edit" | "ro" | "ext" | "dis" | "nav";
export type RowRuntimeState = "idle" | "saving" | "failed";

export interface SettingRowProps {
  label: ReactNode;
  desc?: ReactNode;
  leading?: ReactNode;
  kind?: RowKind;
  state?: RowRuntimeState;
  errorText?: string | null;
  focused?: boolean;
  changed?: boolean;
  highlight?: boolean;
  spec?: OptionSpec;
  value?: unknown;
  dir?: number;
  readonlyText?: string;
  valueText?: ReactNode;
  onMouseEnter?: () => void;
  onClick?: () => void;
}

/**
 * Unified Opus 5.5 Setting / GameConfig row covering all 5 kinds (edit/ro/ext/dis/nav)
 * and 3 runtime states (idle/saving/failed), guaranteeing legibility on white focus.
 */
export function SettingRow({
  label,
  desc,
  leading,
  kind = "edit",
  state = "idle",
  errorText,
  focused = false,
  changed = false,
  highlight = false,
  spec,
  value,
  dir = 1,
  readonlyText,
  valueText,
  onMouseEnter,
  onClick,
}: SettingRowProps) {
  const isInverted = focused && kind !== "dis";
  const kindCls = `k-${kind}`;
  const stateCls = state !== "idle" ? `st-${state}` : "";

  let rightNode: ReactNode = null;
  if (state === "saving") {
    rightNode = (
      <span
        className="inline-flex items-center gap-2.5 text-[20px]"
        style={{ color: isInverted ? "rgba(10,12,17,0.74)" : "rgba(255,255,255,0.85)" }}
      >
        <span className="h-[20px] w-[20px] flex-none animate-spin rounded-full border-2 border-current border-r-transparent" />
        <span>正在应用…</span>
      </span>
    );
  } else if (kind === "ro") {
    rightNode = (
      <span className="ms-row-val inline-flex items-center gap-2 text-[21px]">
        <Lock size={19} className="flex-none opacity-80" />
        <span>{readonlyText ?? (typeof valueText === "string" ? valueText : "只读")}</span>
      </span>
    );
  } else if (kind === "ext") {
    rightNode = (
      <span
        className="ms-row-val inline-flex items-center gap-2 text-[21px]"
        style={{ color: isInverted ? "rgba(10,12,17,0.74)" : "rgba(255,255,255,0.82)" }}
      >
        <span>{valueText ?? "打开"}</span>
        <ExternalLink size={19} className="flex-none opacity-80" />
      </span>
    );
  } else if (valueText !== undefined && spec?.type === "action") {
    rightNode = (
      <span
        className="ms-row-val inline-flex items-center gap-2.5 text-[21px]"
        style={{ color: isInverted ? "rgba(10,12,17,0.74)" : "rgba(255,255,255,0.82)" }}
      >
        <span className="max-w-[300px] truncate">{valueText}</span>
        {kind === "nav" && <ChevronRight size={20} className="flex-none opacity-60" />}
      </span>
    );
  } else if (spec) {
    rightNode = (
      <span className="ms-row-val inline-flex items-center gap-2.5">
        {valueText !== undefined && (
          <span
            className="max-w-[260px] truncate text-[19px]"
            style={{ color: isInverted ? "rgba(10,12,17,0.68)" : "rgba(255,255,255,0.75)" }}
          >
            {valueText}
          </span>
        )}
        <OptionValue spec={spec} value={value} dir={dir} focused={focused} inverted={isInverted} />
      </span>
    );
  } else if (valueText !== undefined) {
    rightNode = (
      <span
        className="ms-row-val inline-flex items-center gap-2 text-[21px]"
        style={{ color: isInverted ? "rgba(10,12,17,0.74)" : "rgba(255,255,255,0.82)" }}
      >
        {valueText}
      </span>
    );
  }

  return (
    <div
      data-focus-item={focused ? "true" : undefined}
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      className={`ms-row cursor-pointer ${kindCls} ${stateCls} ${focused ? "is-focus" : ""}`}
      style={
        highlight && !focused
          ? {
              background: "color-mix(in srgb, var(--glow) 14%, rgba(255,255,255,.04))",
              boxShadow: "inset 0 0 0 1px color-mix(in srgb, var(--glow) 38%, transparent)",
            }
          : undefined
      }
    >
      {changed && (
        <span
          className="absolute left-[8px] top-1/2 h-[8px] w-[8px] -translate-y-1/2 rounded-full"
          style={{ background: isInverted ? "#0a0c11" : "#ffffff" }}
        />
      )}

      {leading && (
        <span
          className="flex h-[48px] w-[48px] flex-none items-center justify-center rounded-[14px]"
          style={{
            background: isInverted ? "rgba(10,12,17,0.08)" : "rgba(255,255,255,0.1)",
          }}
        >
          {leading}
        </span>
      )}

      <div className="min-w-0 flex-1">
        <div className="ms-row-title truncate text-[23px] font-normal leading-snug">{label}</div>
        {state === "failed" && errorText ? (
          <div className="ms-row-err mt-1 flex items-start gap-2 text-[17px] leading-snug">
            <AlertTriangle size={17} className="mt-0.5 flex-none" />
            <span>{errorText}</span>
          </div>
        ) : desc ? (
          <div
            className="ms-row-sub mt-1 text-[17px] leading-snug"
            style={{
              color:
                kind === "dis"
                  ? isInverted
                    ? "rgba(255,255,255,0.88)"
                    : "var(--dim)"
                  : isInverted
                    ? "rgba(10,12,17,0.64)"
                    : "var(--faint)",
            }}
          >
            {desc}
          </div>
        ) : null}
      </div>

      <div className="flex-none">{rightNode}</div>
    </div>
  );
}

import { CloudDownload, HardDrive } from "lucide-react";
import type { AccountProvider, GameSource } from "../lib/bridge";

export type PlatformIconSource = GameSource | AccountProvider;

const PLATFORM_TITLE: Record<PlatformIconSource, string> = {
  steam: "Steam",
  psn: "PlayStation",
  epic: "Epic Games",
  xbox: "Xbox",
  local: "本地游戏",
};

export interface PlatformIconProps {
  source: PlatformIconSource;
  size?: number;
  className?: string;
  title?: string;
}

/** Crisp monochrome vector platform badge icon (Steam / PlayStation / Epic / Xbox / Local). */
export function PlatformIcon({ source, size = 18, className = "", title }: PlatformIconProps) {
  const label = title ?? PLATFORM_TITLE[source];
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      className={`inline-flex flex-none items-center justify-center align-middle ${className}`}
      style={{ width: size, height: size }}
    >
      {source === "steam" && (
        <svg viewBox="0 0 24 24" width={size} height={size} fill="currentColor" aria-hidden="true">
          <path d="M12 2a10 10 0 0 0-9.95 9.05l5.36 2.22a2.84 2.84 0 0 1 1.6-.49l.25.01 2.4-3.47v-.05a3.78 3.78 0 1 1 3.78 3.78h-.09l-3.42 2.44c0 .08.01.16.01.24a2.85 2.85 0 0 1-5.65.54L2.46 14.7A10 10 0 1 0 12 2Zm-3.7 14.37-1.22-.5a2.14 2.14 0 0 0 3.92.25 2.13 2.13 0 0 0-1.15-2.79l1.26.52a1.57 1.57 0 1 1-2.81 2.52Zm7.14-4.58a2.52 2.52 0 1 0-2.52-2.52 2.52 2.52 0 0 0 2.52 2.52Zm0-4.15a1.63 1.63 0 1 1-1.63 1.63 1.63 1.63 0 0 1 1.63-1.63Z" />
        </svg>
      )}
      {source === "psn" && (
        <svg viewBox="0 0 24 24" width={size} height={size} fill="currentColor" aria-hidden="true">
          <path d="M9.6 4.2v15.4l3 1V8.4c0-.6.3-.9.8-.7.6.2.9.8.9 1.5v4.3c2.4 1.1 4.4.1 4.4-2.8 0-2.7-1.2-4.2-4.1-5.2L9.6 4.2ZM3.1 16.4c-1.7.6-1.9 2-.3 2.6 1.5.5 3.6.5 5.6-.2l.4-.1v-2.1l-1.8.6c-.9.3-1.8.2-2.1-.1-.2-.3.2-.7 1-.9l2.9-1v-2.1l-5.7 3.3Zm17.8-.2c-1.5-.5-3.5-.5-5.6.2l-1.7.6v2.1l3.5-1.2c.9-.3 1.7-.2 2 .1.3.3-.2.7-1 .9l-4.5 1.5v2.1l7.1-2.5c1.8-.6 2-2 .2-3.8Z" />
        </svg>
      )}
      {source === "epic" && (
        <svg viewBox="0 0 24 24" width={size} height={size} fill="currentColor" aria-hidden="true">
          <path d="M5.2 2.5h13.6c.94 0 1.7.76 1.7 1.7v11.35c0 .75-.37 1.45-1 1.87l-6.6 4.28a1.65 1.65 0 0 1-1.8 0l-6.6-4.28a2.24 2.24 0 0 1-1-1.87V4.2c0-.94.76-1.7 1.7-1.7Zm3.3 4.2v10.2h7v-2.1h-4.6v-2.1h4v-2h-4V8.8h4.5V6.7h-6.9Z" />
        </svg>
      )}
      {source === "xbox" && (
        <svg viewBox="0 0 24 24" width={size} height={size} fill="currentColor" aria-hidden="true">
          <path d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2Zm4.75 3.25a8.18 8.18 0 0 1 2.75 3.63c-1.56-1.36-3.36-2.42-4.72-2.97 0 0 .93-.66 1.97-.66Zm-9.5 0c1.04 0 1.97.66 1.97.66-1.36.55-3.16 1.61-4.72 2.97a8.18 8.18 0 0 1 2.75-3.63Zm4.75.49c1.22 0 2.53.55 3.16.92-1.15.65-2.34 1.56-3.16 2.4-.82-.84-2.01-1.75-3.16-2.4.63-.37 1.94-.92 3.16-.92ZM5.16 16.57A8.07 8.07 0 0 1 4.1 10.6c1.12-1.12 2.66-2.17 4.22-2.85 1.07.76 2.13 1.72 2.92 2.66-1.88 2.02-4.36 4.74-6.08 6.16Zm13.68 0c-1.72-1.42-4.2-4.14-6.08-6.16.79-.94 1.85-1.9 2.92-2.66 1.56.68 3.1 1.73 4.22 2.85a8.07 8.07 0 0 1-1.06 5.97ZM12 20a8.02 8.02 0 0 1-5.4-2.08c1.56-1.18 3.74-3.58 5.4-5.45 1.66 1.87 3.84 4.27 5.4 5.45A8.02 8.02 0 0 1 12 20Z" />
        </svg>
      )}
      {source === "local" && (
        <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <rect x="3" y="4" width="18" height="12" rx="2" />
          <path d="M8 20h8" />
          <path d="M12 16v4" />
        </svg>
      )}
    </span>
  );
}

export interface InstallStatusIconProps {
  installed: boolean;
  size?: number;
  className?: string;
}

/** Compact monochrome icon indicating local install state (installed on drive vs cloud/uninstalled). */
export function InstallStatusIcon({ installed, size = 16, className = "" }: InstallStatusIconProps) {
  const label = installed ? "已安装" : "未安装";
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      data-install-status={installed ? "installed" : "uninstalled"}
      className={`inline-flex flex-none items-center justify-center align-middle ${className}`}
      style={{ width: size, height: size }}
    >
      {installed ? (
        <HardDrive size={size} strokeWidth={1.9} aria-hidden="true" />
      ) : (
        <CloudDownload size={size} strokeWidth={1.9} aria-hidden="true" />
      )}
    </span>
  );
}

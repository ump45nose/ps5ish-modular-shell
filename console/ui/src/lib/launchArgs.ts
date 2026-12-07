/**
 * Windows-style launch argument parser & formatter that preserves argument array boundaries
 * and spaces inside quoted arguments (e.g. --mods-path "E:\Games\My Mods" --no-terminal).
 */
export function parseLaunchArgs(raw: string): string[] {
  const out: string[] = [];
  let cur = "";
  let inQuotes = false;
  let tokenStarted = false;

  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    if (ch === "\\") {
      let end = i;
      while (raw[end] === "\\") end++;
      const count = end - i;
      if (raw[end] === '"') {
        cur += "\\".repeat(Math.floor(count / 2));
        if (count % 2) cur += '"';
        else inQuotes = !inQuotes;
        i = end;
      } else {
        cur += "\\".repeat(count);
        i = end - 1;
      }
      tokenStarted = true;
      continue;
    }
    if (ch === '"') {
      inQuotes = !inQuotes;
      tokenStarted = true;
      continue;
    }
    if (!inQuotes && /\s/.test(ch)) {
      if (tokenStarted) {
        out.push(cur);
        cur = "";
        tokenStarted = false;
      }
      continue;
    }
    cur += ch;
    tokenStarted = true;
  }

  if (tokenStarted) {
    out.push(cur);
  }
  return out;
}

export function formatLaunchArgs(args: string[]): string {
  return args
    .map((arg) => {
      if (arg.length === 0) return '""';
      if (/[\s"]/.test(arg)) {
        // Double slashes before a quote (including the closing delimiter).
        const escaped = arg.replace(/(\\*)"/g, '$1$1\\"').replace(/(\\+)$/g, '$1$1');
        return `"${escaped}"`;
      }
      return arg;
    })
    .join(" ");
}

export function formatRecoveryField(field: {
  field: "display_mode" | "hdr" | "controller" | "perf_level";
  original:
    | { type: "display_mode"; value: { display_key: string; mode: { width: number; height: number; refreshNumerator: number; refreshDenominator: number } } }
    | { type: "hdr"; value: { display_key: string; enabled: boolean } }
    | { type: "controller"; value: { swapConfirmBack: boolean; deadzone: number; rumbleStrength: number } }
    | { type: "perf_level"; value: string };
}): { title: string; targetText: string } {
  const o = field.original;
  if (o.type === "display_mode") {
    const m = o.value.mode;
    const hz = m.refreshDenominator > 0 ? Math.round(m.refreshNumerator / m.refreshDenominator) : 60;
    return {
      title: "显示模式",
      targetText: `${m.width} × ${m.height} · ${hz} Hz`,
    };
  }
  if (o.type === "hdr") {
    return {
      title: "HDR 状态",
      targetText: o.value.enabled ? "开启" : "关闭",
    };
  }
  if (o.type === "controller") {
    return {
      title: "外壳手柄配置",
      targetText: `震动 ${Math.round(o.value.rumbleStrength * 100)}% · 死区 ${Math.round(o.value.deadzone * 100)}%`,
    };
  }
  const perfMap: Record<string, string> = {
    global: "跟随全局",
    off: "关闭",
    fps: "仅帧率",
    standard: "标准",
    detail: "详细",
  };
  return {
    title: "性能叠加层",
    targetText: perfMap[o.value] ?? o.value,
  };
}

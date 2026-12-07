import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Check,
  ChevronRight,
  FileCode2,
  Folder,
  FolderSearch,
  HardDrive,
  Pencil,
  RefreshCw,
} from "lucide-react";
import { HintBar } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import {
  api,
  type DiagnosticView,
  type DirectoryEntry,
  type DirectoryPage,
  type LocalCandidateView,
  type LocalGameInput,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

export interface AddLocalProps {
  nav: Nav;
}

type Step = "method" | "browse" | "scan" | "confirm";
type BrowseMode = "scanDir" | "pickExe";

/** Add Local Games: real folder scan, gamepad disk browser, and persistent backend addition. */
export function AddLocal({ nav }: AddLocalProps) {
  const [step, setStep] = useState<Step>("method");
  const [browseMode, setBrowseMode] = useState<BrowseMode>("scanDir");
  const [i, setI] = useState(0);

  // Directory browser state
  const [page, setPage] = useState<DirectoryPage>({ path: null, parent: null, entries: [], nextCursor: null });
  const [browsing, setBrowsing] = useState(false);

  // Scan state
  const [scanDir, setScanDir] = useState("");
  const [scanning, setScanning] = useState(false);
  const [candidates, setCandidates] = useState<LocalCandidateView[]>([]);
  const [truncated, setTruncated] = useState(false);
  const [diagnostics, setDiagnostics] = useState<DiagnosticView[]>([]);
  const [picked, setPicked] = useState<Set<string>>(new Set());

  // Confirm & rename state
  const [queue, setQueue] = useState<LocalCandidateView[]>([]);
  const [names, setNames] = useState<Record<string, string>>({});
  const [submitting, setSubmitting] = useState(false);

  // OSK state (rename candidate or type manual scan path)
  const [kb, setKb] = useState<null | { kind: "rename"; id: string } | { kind: "path" }>(null);
  const [pathDraft, setPathDraft] = useState("");
  const browseListRef = useRef<HTMLDivElement>(null);
  const scanListRef = useRef<HTMLDivElement>(null);
  const confirmListRef = useRef<HTMLDivElement>(null);

  const loadDir = useCallback(async (dir?: string, cursor?: string, append = false) => {
    setBrowsing(true);
    try {
      const res = await api.localBrowseDir(dir, cursor);
      setPage((prev) =>
        append
          ? {
              ...res.data,
              entries: [...prev.entries, ...res.data.entries],
            }
          : res.data,
      );
      if (!append) setI(0);
    } catch {
      // Error surfaced via bridge toast
    } finally {
      setBrowsing(false);
    }
  }, []);

  const runFolderScan = useCallback(async (dir: string) => {
    setScanDir(dir);
    setStep("scan");
    setI(0);
    setScanning(true);
    setCandidates([]);
    setTruncated(false);
    setDiagnostics([]);
    try {
      const res = await api.localScanFolder(dir);
      const list = res.data.candidates;
      setCandidates(list);
      setTruncated(res.data.truncated);
      setDiagnostics(res.data.diagnostics);
      // Pre-select high-confidence candidates (supports both 0..1 and 0..100 score scales).
      const high = list.filter((c) => (c.score <= 1 ? c.score >= 0.7 : c.score >= 70)).map((c) => c.candidateId);
      setPicked(new Set(high.length ? high : list.slice(0, 1).map((c) => c.candidateId)));
    } catch {
      // Error surfaced via bridge toast
    } finally {
      setScanning(false);
    }
  }, []);

  const enterBrowse = (mode: BrowseMode) => {
    setBrowseMode(mode);
    setStep("browse");
    void loadDir(undefined, undefined, false);
  };

  const finish = async () => {
    if (submitting || queue.length === 0) return;
    setSubmitting(true);
    try {
      const items: LocalGameInput[] = queue.map((c) => ({
        candidateId: c.candidateId,
        title: (names[c.candidateId] ?? c.title).trim() || c.title,
      }));
      const res = await api.localAddGames(items);
      sfx.confirm();
      toast.push({
        kind: "info",
        title: `已添加 ${res.data.gameIds.length} 款本地游戏`,
        body: "可在游戏库 → 来源 → 本地游戏 中查看",
      });
      nav.go("library");
    } catch {
      // Error surfaced via bridge toast
    } finally {
      setSubmitting(false);
    }
  };

  const visibleEntries =
    browseMode === "scanDir" ? page.entries.filter((e) => e.kind === "directory") : page.entries;
  const hasMore = Boolean(page.nextCursor);
  const browseTotal = visibleEntries.length + (hasMore ? 1 : 0);

  useEffect(() => {
    const maxCount =
      step === "method"
        ? 2
        : step === "browse"
          ? Math.max(1, browseTotal)
          : step === "scan"
            ? candidates.length + 1
            : queue.length + 1;
    setI((cur) => Math.min(cur, Math.max(0, maxCount - 1)));
  }, [step, browseTotal, candidates.length, queue.length]);

  useScrollFocused(browseListRef, i, {
    active: step === "browse" && kb === null,
    margin: 20,
    resetKey: page.path ?? "__root__",
  });
  useScrollFocused(scanListRef, i, {
    active: step === "scan" && i < candidates.length && kb === null,
    margin: 20,
    resetKey: scanDir,
  });
  useScrollFocused(confirmListRef, i, {
    active: step === "confirm" && i < queue.length && kb === null,
    margin: 20,
    resetKey: step,
  });

  const openEntry = (entry: DirectoryEntry) => {
    if (entry.kind === "exe") {
      if (!entry.candidateId) {
        sfx.edge();
        toast.push({ kind: "info", title: "无法添加该文件", body: "请选择有效的游戏主程序 (.exe)" });
        return;
      }
      sfx.open();
      const cand: LocalCandidateView = {
        candidateId: entry.candidateId,
        title: entry.name.replace(/\.exe$/i, ""),
        fileName: entry.name,
        score: 1,
        reasons: ["手动选择"],
      };
      setQueue([cand]);
      setStep("confirm");
      setI(0);
      return;
    }
    if (entry.dir) {
      sfx.open();
      void loadDir(entry.dir, undefined, false);
    }
  };

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      const n =
        step === "method"
          ? 2
          : step === "browse"
            ? browseTotal
            : step === "scan"
              ? candidates.length + 1
              : queue.length + 1;

      if (a === "up" || (step === "method" && a === "left")) i > 0 ? (sfx.tick("up"), setI(i - 1)) : sfx.edge();
      if (a === "down" || (step === "method" && a === "right")) i < n - 1 ? (sfx.tick("down"), setI(i + 1)) : sfx.edge();

      if (a === "back") {
        sfx.back();
        if (step === "method") return nav.back();
        if (step === "browse" && page.path) {
          void loadDir(page.parent ?? undefined, undefined, false);
          return;
        }
        if (step === "confirm" && candidates.length > 0 && browseMode === "scanDir") {
          setStep("scan");
          setI(0);
          return;
        }
        setStep("method");
        setI(0);
        return;
      }

      if (step === "browse") {
        if (a === "square" && browseMode === "scanDir") {
          if (page.path) {
            sfx.confirm();
            void runFolderScan(page.path);
          } else {
            sfx.edge();
            toast.push({ kind: "info", title: "请先进入一个磁盘或文件夹", body: "进入目标目录后按 □ 开始扫描" });
          }
          return;
        }
        if (a === "triangle" && browseMode === "scanDir") {
          sfx.open();
          setPathDraft(page.path ?? "");
          setKb({ kind: "path" });
          return;
        }
      }

      if (step === "confirm" && a === "triangle" && i < queue.length) {
        sfx.open();
        setKb({ kind: "rename", id: queue[i].candidateId });
        return;
      }

      if (a !== "confirm") return;

      if (step === "method") {
        sfx.open();
        enterBrowse(i === 0 ? "scanDir" : "pickExe");
        return;
      }

      if (step === "browse") {
        if (hasMore && i === visibleEntries.length && page.nextCursor) {
          sfx.confirm();
          void loadDir(page.path ?? undefined, page.nextCursor, true);
          return;
        }
        const entry = visibleEntries[i];
        if (entry) openEntry(entry);
        return;
      }

      if (step === "scan") {
        if (i < candidates.length) {
          const cid = candidates[i].candidateId;
          const next = new Set(picked);
          if (next.has(cid)) next.delete(cid);
          else next.add(cid);
          sfx.toggle(next.has(cid));
          setPicked(next);
          return;
        }
        if (picked.size === 0) return sfx.edge();
        sfx.open();
        setQueue(candidates.filter((c) => picked.has(c.candidateId)));
        setStep("confirm");
        setI(0);
        return;
      }

      if (step === "confirm" && i === queue.length) {
        void finish();
      }
    },
    kb === null,
  );

  const methodCard = (k: number, icon: ReactNode, title: string, body: string) => (
    <div
      key={k}
      onMouseEnter={() => setI(k)}
      onClick={() => {
        setI(k);
        sfx.open();
        enterBrowse(k === 0 ? "scanDir" : "pickExe");
      }}
      className={`relative h-[300px] w-[540px] cursor-pointer rounded-[24px] p-9 ${i === k ? "pop" : ""}`}
      style={{
        background: i === k ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)",
        ["--r" as string]: "24px",
      }}
    >
      {icon}
      <div className="mt-8 text-[28px] font-semibold">{title}</div>
      <div className="mt-2 text-[18px] leading-relaxed text-white/60">{body}</div>
      {i === k && <span className="focus-ring" style={{ inset: -7 }} />}
    </div>
  );

  const formatScore = (score: number) => `${Math.round(score <= 1 ? score * 100 : score)}%`;

  return (
    <div
      className="absolute inset-0"
      style={{
        background:
          "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)",
      }}
    >
      <div className="absolute left-[96px] top-[56px]">
        <div className="text-[18px] text-white/50">游戏库</div>
        <div className="text-[38px] font-light">添加本地游戏</div>
      </div>

      <AnimatePresence mode="wait">
        <motion.div
          key={step}
          initial={{ opacity: 0, x: 30 }}
          animate={{ opacity: 1, x: 0 }}
          exit={{ opacity: 0, x: -20 }}
          transition={{ duration: 0.25 }}
          className="absolute bottom-[110px] left-[96px] right-[96px] top-[190px]"
        >
          {step === "method" && (
            <div className="flex gap-8">
              {methodCard(
                0,
                <FolderSearch size={56} strokeWidth={1.4} />,
                "扫描文件夹",
                "选择本机磁盘或游戏目录，自动识别可启动的游戏主程序并过滤安装器与崩溃处理器。",
              )}
              {methodCard(
                1,
                <FileCode2 size={56} strokeWidth={1.4} />,
                "手动浏览 .exe",
                "用手柄逐级浏览本机磁盘与文件夹，直接选择绿色版或独立安装游戏的 .exe 启动文件。",
              )}
            </div>
          )}

          {step === "browse" && (
            <div className="flex h-full flex-col">
              <div className="mb-5 flex items-center justify-between">
                <div className="flex items-center gap-2.5 font-mono text-[18px] text-white/75">
                  <HardDrive size={19} />
                  <span>{page.path ?? "此电脑"}</span>
                  {browsing && <RefreshCw size={17} className="ml-2 animate-spin text-[color:var(--glow)]" />}
                </div>
                {browseMode === "scanDir" && (
                  <div className="flex items-center gap-3">
                    {page.path && (
                      <button
                        onClick={() => void runFolderScan(page.path!)}
                        className="rounded-full bg-white px-5 py-2 text-[16px] font-semibold text-[#0b0d12]"
                      >
                        扫描当前目录
                      </button>
                    )}
                    <button
                      onClick={() => {
                        setPathDraft(page.path ?? "");
                        setKb({ kind: "path" });
                      }}
                      className="rounded-full bg-white/12 px-5 py-2 text-[16px] text-white/90"
                    >
                      手动输入路径
                    </button>
                  </div>
                )}
              </div>

              <div ref={browseListRef} className="scrollbar-none -mx-4 -my-3 flex-1 space-y-2 overflow-y-auto px-4 py-3">
                {visibleEntries.length === 0 && !browsing && (
                  <div className="flex h-[260px] flex-col items-center justify-center gap-2 rounded-[18px] bg-white/[.03] text-white/50">
                    <div className="text-[20px]">当前目录下没有可选项</div>
                    {browseMode === "scanDir" && page.path && (
                      <div className="text-[16px]">按 □ 直接扫描当前目录，或按 ○ 返回上级</div>
                    )}
                  </div>
                )}
                {visibleEntries.map((e, k) => (
                  <div
                    key={`${e.kind}-${e.dir ?? e.candidateId ?? e.name}`}
                    data-focus-item={i === k ? "true" : undefined}
                    onMouseEnter={() => setI(k)}
                    onClick={() => openEntry(e)}
                    className="relative flex h-[68px] cursor-pointer items-center gap-4 rounded-[14px] px-5 text-[19px]"
                    style={{ background: i === k ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)" }}
                  >
                    {e.kind === "exe" ? (
                      <FileCode2 size={22} className="text-[color:var(--glow)]" />
                    ) : !page.path ? (
                      <HardDrive size={22} />
                    ) : (
                      <Folder size={22} className="text-white/65" />
                    )}
                    <span className="flex-1 truncate">{e.name}</span>
                    {e.kind === "directory" && <ChevronRight size={20} className="text-white/40" />}
                    {i === k && <span className="focus-ring" style={{ inset: -4 }} />}
                  </div>
                ))}
                {hasMore && (
                  <div
                    data-focus-item={i === visibleEntries.length ? "true" : undefined}
                    onMouseEnter={() => setI(visibleEntries.length)}
                    onClick={() => page.nextCursor && void loadDir(page.path ?? undefined, page.nextCursor, true)}
                    className="relative flex h-[64px] cursor-pointer items-center justify-center rounded-[14px] text-[18px] text-white/80"
                    style={{
                      background: i === visibleEntries.length ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.06)",
                    }}
                  >
                    加载更多目录项…
                    {i === visibleEntries.length && <span className="focus-ring" style={{ inset: -4 }} />}
                  </div>
                )}
              </div>
            </div>
          )}

          {step === "scan" && (
            <div className="grid h-full grid-cols-[1fr_420px] gap-10">
              <div className="flex min-h-0 min-w-0 flex-col">
                <div className="mb-4 flex items-center gap-4 text-[18px] text-white/70">
                  {scanning ? (
                    <RefreshCw size={20} className="animate-spin text-[color:var(--glow)]" />
                  ) : (
                    <Check size={20} className="text-emerald-300" />
                  )}
                  <span className="truncate">
                    {scanning ? `正在扫描 ${scanDir}…` : `扫描完成 · 找到 ${candidates.length} 个候选程序`}
                  </span>
                </div>

                <div ref={scanListRef} className="scrollbar-none -mx-4 -my-3 flex-1 space-y-3 overflow-y-auto px-4 py-3">
                  {!scanning && candidates.length === 0 && (
                    <div className="flex h-[240px] flex-col items-center justify-center rounded-[18px] bg-white/[.04] text-white/55">
                      <div className="text-[20px]">未在该目录发现可添加的游戏程序</div>
                      <div className="mt-2 text-[15px] text-white/40">按 ○ 返回重新选择目录或改用手动浏览 .exe</div>
                    </div>
                  )}
                  {candidates.map((c, k) => {
                    const checked = picked.has(c.candidateId);
                    return (
                      <div
                        key={c.candidateId}
                        data-focus-item={i === k ? "true" : undefined}
                        onMouseEnter={() => setI(k)}
                        onClick={() => {
                          const next = new Set(picked);
                          if (next.has(c.candidateId)) next.delete(c.candidateId);
                          else next.add(c.candidateId);
                          sfx.toggle(next.has(c.candidateId));
                          setPicked(next);
                        }}
                        className="relative flex min-h-[88px] cursor-pointer items-center gap-5 rounded-[18px] px-5 py-3"
                        style={{ background: i === k ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)" }}
                      >
                        <span
                          className="flex h-[30px] w-[30px] flex-none items-center justify-center rounded-[8px] border-2"
                          style={{
                            borderColor: checked ? "var(--glow)" : "rgba(255,255,255,.3)",
                            background: checked ? "var(--glow)" : "transparent",
                          }}
                        >
                          {checked && <Check size={18} className="text-black" />}
                        </span>
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-[20px] font-medium">{c.title}</div>
                          <div className="truncate font-mono text-[14px] text-white/45">{c.fileName}</div>
                          {c.reasons.length > 0 && (
                            <div className="mt-1 truncate text-[13px] text-white/45">{c.reasons.join(" · ")}</div>
                          )}
                        </div>
                        <span className="flex-none text-[15px] text-emerald-300">置信度 {formatScore(c.score)}</span>
                        {i === k && <span className="focus-ring" style={{ inset: -5 }} />}
                      </div>
                    );
                  })}
                </div>

                <div className="pt-4">
                  <button
                    onMouseEnter={() => setI(candidates.length)}
                    onClick={() => {
                      if (picked.size === 0) return sfx.edge();
                      sfx.open();
                      setQueue(candidates.filter((c) => picked.has(c.candidateId)));
                      setStep("confirm");
                      setI(0);
                    }}
                    className="relative h-[60px] rounded-full px-10 text-[20px] font-semibold"
                    style={{
                      background: i === candidates.length ? "#fff" : "rgba(255,255,255,.15)",
                      color: i === candidates.length ? "#000" : "#fff",
                      ["--r" as string]: "999px",
                    }}
                  >
                    继续 · 已选 {picked.size} 款
                    {i === candidates.length && <span className="focus-ring pop" />}
                  </button>
                </div>
              </div>

              <div className="rounded-[22px] bg-white/[.04] p-6 text-[16px] leading-relaxed text-white/60">
                <div className="mb-3 text-[18px] text-white/85">扫描说明</div>
                <p>后端自动过滤卸载程序、崩溃处理器、运行库安装器等非游戏可执行文件。</p>
                {truncated && (
                  <p className="mt-3 text-amber-200/85">目录文件较多，已截断部分结果；建议选择更具体的子目录扫描。</p>
                )}
                {diagnostics.length > 0 && (
                  <div className="mt-4 space-y-2 rounded-[12px] bg-amber-300/10 p-3.5 text-[14px] text-amber-100/85">
                    {diagnostics.slice(0, 3).map((d, idx) => (
                      <div key={idx}>{d.message}</div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          )}

          {step === "confirm" && (
            <div className="flex h-full flex-col">
              <div className="mb-4 text-[18px] text-white/60">确认游戏名称后写入游戏库 · 按 △ 重命名</div>
              <div ref={confirmListRef} className="scrollbar-none -mx-4 -my-3 flex-1 space-y-3 overflow-y-auto px-4 py-3">
                {queue.map((c, k) => (
                  <div
                    key={c.candidateId}
                    data-focus-item={i === k ? "true" : undefined}
                    onMouseEnter={() => setI(k)}
                    onClick={() => setKb({ kind: "rename", id: c.candidateId })}
                    className="relative flex cursor-pointer items-center gap-6 rounded-[20px] px-6 py-5"
                    style={{ background: i === k ? "rgba(255,255,255,.12)" : "rgba(255,255,255,.04)" }}
                  >
                    <div className="flex h-[72px] w-[72px] flex-none items-center justify-center rounded-[14px] bg-white/10">
                      <FileCode2 size={34} className="text-[color:var(--glow)]" />
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-3 text-[25px] font-medium">
                        <span className="truncate">{names[c.candidateId] ?? c.title}</span>
                        <Pencil size={18} className="flex-none text-white/45" />
                      </div>
                      <div className="mt-1 truncate font-mono text-[14px] text-white/45">{c.fileName}</div>
                    </div>
                    {i === k && <span className="focus-ring" style={{ inset: -5 }} />}
                  </div>
                ))}
              </div>
              <div className="pt-4">
                <button
                  onMouseEnter={() => setI(queue.length)}
                  onClick={() => void finish()}
                  className="relative h-[60px] rounded-full px-10 text-[20px] font-semibold"
                  style={{
                    background: i === queue.length ? "#fff" : "rgba(255,255,255,.15)",
                    color: i === queue.length ? "#000" : "#fff",
                    ["--r" as string]: "999px",
                  }}
                >
                  {submitting ? "正在添加…" : `添加到游戏库（${queue.length} 款）`}
                  {i === queue.length && <span className="focus-ring pop" />}
                </button>
              </div>
            </div>
          )}
        </motion.div>
      </AnimatePresence>

      <HintBar
        items={[
          { g: "dpad", label: "选择" },
          { g: "cross", label: "确认" },
          ...(step === "browse" && browseMode === "scanDir"
            ? [
                { g: "square" as const, label: "扫描当前目录" },
                { g: "triangle" as const, label: "输入路径" },
              ]
            : []),
          ...(step === "confirm" ? [{ g: "triangle" as const, label: "重命名" }] : []),
          { g: "circle", label: "上一步" },
        ]}
      />

      <AnimatePresence>
        {kb?.kind === "rename" && (
          <Keyboard
            key="rename"
            title="游戏名称"
            value={names[kb.id] ?? queue.find((c) => c.candidateId === kb.id)?.title ?? ""}
            onChange={(v) => setNames((prev) => ({ ...prev, [kb.id]: v }))}
            zh
            onDone={() => setKb(null)}
            onClose={() => setKb(null)}
          />
        )}
        {kb?.kind === "path" && (
          <Keyboard
            key="path"
            title="输入要扫描的文件夹路径"
            value={pathDraft}
            onChange={setPathDraft}
            placeholder="例如：D:\Games"
            onDone={(v) => {
              const dir = v.trim();
              setKb(null);
              if (dir) void runFolderScan(dir);
            }}
            onClose={() => setKb(null)}
          />
        )}
      </AnimatePresence>
    </div>
  );
}

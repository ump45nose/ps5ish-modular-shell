import { useCallback, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, NotebookPen, RefreshCw } from "lucide-react";
import { Backdrop } from "./Backdrop";
import { SmartImg } from "./SmartImg";
import { noteLines } from "./NoteStrip";
import { Dialog } from "./Dialog";
import { Glyph } from "./Glyph";
import { Keyboard } from "./Keyboard";
import { api, normalizeIpcError, onInvalidatedDomain, type GameView } from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import { formatPlaytime } from "../screens/HomeInfo";

export interface NotesSheetProps {
  game: GameView;
  backgroundGame?: string;
  onClose: () => void;
  onSaved?: (raw: string) => void;
}

/**
 * Full-screen dual-column Notes Editor bound strictly to the viewed game A.
 * Preserves async I/O protection: read failures block destructive overwrite and allow retry;
 * save failures keep the draft intact and guard against accidental dismissal.
 */
export function NotesSheet({ game, backgroundGame, onClose, onSaved }: NotesSheetProps) {
  const [draft, setDraft] = useState("");
  const [saved, setSaved] = useState("");
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [didSave, setDidSave] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [keyboard, setKeyboard] = useState(false);

  const onSavedRef = useRef(onSaved);
  onSavedRef.current = onSaved;
  const ioBusy = useRef(false);
  const dirtyRef = useRef(false);
  const editingKeyboard = useRef(false);
  const loadGeneration = useRef(0);

  const dirty = !loading && !loadError && draft !== saved;
  dirtyRef.current = dirty || saveError !== null;

  const load = useCallback(async () => {
    if (ioBusy.current || dirtyRef.current || editingKeyboard.current) return;
    const generation = ++loadGeneration.current;
    ioBusy.current = true;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await api.notesGet(game.id, { silent: true });
      if (generation !== loadGeneration.current) return;
      const text = res.data ?? "";
      setDraft(text);
      setSaved(text);
      setSaveError(null);
      onSavedRef.current?.(text);
    } catch (err) {
      if (generation !== loadGeneration.current) return;
      setLoadError(normalizeIpcError(err).message || "暂时无法读取本机笔记，请重试。");
    } finally {
      if (generation === loadGeneration.current) {
        ioBusy.current = false;
        setLoading(false);
      }
    }
  }, [game.id]);

  useEffect(() => {
    dirtyRef.current = false;
    void load();
    const unsubscribe = onInvalidatedDomain("notes", () => void load());
    return () => {
      unsubscribe();
      loadGeneration.current++;
      ioBusy.current = false;
    };
  }, [load]);

  const save = useCallback(
    async (closeAfter = false) => {
      if (loading || loadError || ioBusy.current) return;
      ioBusy.current = true;
      setSaving(true);
      setSaveError(null);
      const snapshotDraft = draft;
      try {
        await api.notesSave(game.id, snapshotDraft, { silent: true });
        setSaved(snapshotDraft);
        setSaveError(null);
        setDidSave(true);
        dirtyRef.current = false;
        onSavedRef.current?.(snapshotDraft);
        toast.push({ kind: "info", title: "笔记已保存", body: game.title });
        if (closeAfter) {
          onClose();
        }
      } catch (err) {
        const msg = normalizeIpcError(err).message || "没能保存，文字仍在。请重试，或先复制文字再离开。";
        setSaveError(msg);
        setLeaving(false);
      } finally {
        ioBusy.current = false;
        setSaving(false);
      }
    },
    [draft, game.id, game.title, loadError, loading, onClose],
  );

  const requestLeave = useCallback(() => {
    if (editingKeyboard.current) return;
    if (ioBusy.current && saving) {
      toast.push({ kind: "info", title: "笔记正在保存，请稍候" });
      return;
    }
    if (dirty || saveError) {
      setLeaving(true);
      return;
    }
    onClose();
  }, [dirty, onClose, saveError, saving]);

  const openKeyboard = useCallback(() => {
    if (loading || loadError || saving) return;
    editingKeyboard.current = true;
    sfx.open();
    setKeyboard(true);
  }, [loadError, loading, saving]);

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (a === "back") {
        sfx.back();
        requestLeave();
        return;
      }
      if (loading || saving) return;
      if (loadError) {
        if (a === "confirm") {
          sfx.confirm();
          void load();
        }
        return;
      }
      if (a === "triangle") {
        if (dirty || saveError) {
          sfx.confirm();
          void save(false);
        }
        return;
      }
      if (a === "confirm") {
        openKeyboard();
      }
    },
    !leaving && !keyboard,
  );

  const lineCount = noteLines(draft).length;
  const canSave = !loading && !loadError && !saving && (dirty || Boolean(saveError));

  return (
    <>
      <motion.div
        role="dialog"
        aria-modal="true"
        aria-label={`${game.title}的笔记`}
        initial={{ opacity: 0 }}
        animate={{ opacity: 1 }}
        exit={{ opacity: 0 }}
        transition={{ duration: 0.28 }}
        className="absolute inset-0 z-[70]"
      >
        <Backdrop images={[game.media.hero, game.media.cover]} blur={28} dim={0.64} vignette="flat" kenBurns={false} />
        <div
          className="absolute inset-0"
          style={{ background: "linear-gradient(90deg, rgba(5,7,13,.22), rgba(5,7,13,.74) 54%, rgba(5,7,13,.88))" }}
        />

        {/* Header */}
        <div className="absolute left-[96px] right-[96px] top-[66px] flex items-center justify-between">
          <h2 className="text-[34px] font-light tracking-wide">笔记</h2>
          <button
            aria-label="关闭笔记"
            onClick={requestLeave}
            className="flex items-center gap-3 text-[18px] text-white/65 transition-colors hover:text-white"
          >
            <Glyph kind="circle" />
            返回
          </button>
        </div>

        {/* Left column: strictly bound to viewed game A */}
        <motion.div
          initial={{ opacity: 0, x: -16 }}
          animate={{ opacity: 1, x: 0 }}
          transition={{ duration: 0.36 }}
          className="absolute left-[96px] top-[222px] w-[340px]"
        >
          <SmartImg
            srcs={[game.media.cover, game.media.hero]}
            alt={game.title}
            className="h-[342px] w-[228px] rounded-[8px] object-cover shadow-2xl"
            fallback={
              <div className="flex h-[342px] w-[228px] flex-col items-center justify-center gap-3 rounded-[8px] bg-white/10 p-6 text-center">
                <NotebookPen size={36} className="text-white/55" />
                <span className="text-[18px] font-medium">{game.title}</span>
              </div>
            }
          />
          <h3 className="mt-8 text-[28px] font-light leading-snug text-white">{game.title}</h3>
          <p className="mt-3 text-[17px] text-white/45">已玩 {formatPlaytime(game.playtimeSeconds)}</p>
          {backgroundGame && (
            <p
              data-background-game-notice
              className="mt-7 rounded-[12px] border border-white/10 bg-white/[.05] px-4 py-3 text-[16px] leading-relaxed text-white/65"
            >
              后台运行：{backgroundGame}
              <br />
              当前记录属于 {game.title}
            </p>
          )}
        </motion.div>

        {/* Right column: editor / read-error guard */}
        <motion.div
          initial={{ opacity: 0, y: 14 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.36, delay: 0.05 }}
          className="absolute bottom-[164px] left-[550px] right-[96px] top-[222px] flex flex-col"
        >
          <div className="flex items-baseline justify-between border-b border-white/15 pb-6">
            <span className="text-[23px] font-light">留给下次的自己</span>
            <span className="text-[15px] text-white/40">
              {loading ? "正在读取…" : `${lineCount || "暂无"} 条记录 · 首页自动轮换`}
            </span>
          </div>

          {loading ? (
            <div className="flex flex-1 items-center justify-center gap-3 text-[20px] text-white/60">
              <span className="h-5 w-5 animate-spin rounded-full border-2 border-white/30 border-t-white" />
              正在读取本机笔记…
            </div>
          ) : loadError ? (
            <div className="mt-10 flex flex-col items-start gap-4 rounded-[20px] border border-rose-400/25 bg-rose-500/10 p-7">
              <div className="flex items-center gap-3 text-[22px] font-medium text-rose-200">
                <AlertTriangle size={24} />
                没能读取这款游戏的笔记
              </div>
              <p className="text-[18px] leading-relaxed text-white/75">{loadError}</p>
              <p className="text-[15px] text-white/50">为保护原有记录，读取失败时暂不允许覆盖保存。</p>
              <button
                onClick={() => void load()}
                className="ms-btn ms-btn-primary is-focus mt-2 h-[54px] px-7 text-[18px]"
              >
                <RefreshCw size={18} />
                重试读取
              </button>
            </div>
          ) : (
            <>
              <textarea
                aria-label="笔记内容"
                disabled={saving}
                value={draft}
                onChange={(e) => {
                  setDraft(e.target.value);
                  setDidSave(false);
                }}
                placeholder="记下一个地点、一条线索，或下次想完成的事。"
                className="mt-7 min-h-0 flex-1 resize-none border-0 border-b border-white/10 bg-transparent py-2 text-[27px] font-light leading-[2.05] tracking-wide text-white/90 outline-none placeholder:text-white/25 focus:border-white/45 disabled:opacity-60"
              />
              <div className="mt-5 flex items-center justify-between gap-5 text-[16px]">
                <p role="status" className={saveError ? "text-rose-200" : "text-white/45"}>
                  {saving
                    ? "正在保存…"
                    : saveError || (dirty ? "修改尚未保存" : didSave ? "已保存" : "记录保存在本机")}
                </p>
                <span className="shrink-0 text-white/30">换行添加下一条记录</span>
              </div>
            </>
          )}
        </motion.div>

        {/* Bottom action bar */}
        <div className="absolute bottom-[58px] right-[96px] flex items-center gap-9">
          <button
            onClick={openKeyboard}
            disabled={loading || Boolean(loadError) || saving}
            className="flex items-center gap-3 text-[18px] text-white/65 transition-colors hover:text-white disabled:opacity-35"
          >
            <Glyph kind="cross" />
            屏幕键盘
          </button>
          <button
            onClick={() => void save(false)}
            disabled={!canSave}
            className="flex h-[56px] items-center gap-3 rounded-full bg-white px-8 text-[20px] font-medium text-black transition-opacity disabled:opacity-35"
          >
            <Glyph kind="triangle" inverted />
            {saving ? "保存中…" : saveError ? "重试保存" : "保存"}
          </button>
        </div>
      </motion.div>

      <AnimatePresence>
        {keyboard && (
          <Keyboard
            title={`${game.title} · 笔记`}
            value={draft}
            onChange={(v) => {
              setDraft(v);
              setDidSave(false);
            }}
            onDone={(v) => {
              editingKeyboard.current = false;
              setDraft(v);
              setDidSave(false);
              setKeyboard(false);
            }}
            onClose={() => {
              editingKeyboard.current = false;
              setKeyboard(false);
            }}
            placeholder="记下一个地点、一条线索，或下次想完成的事"
            zh
          />
        )}
        {leaving && (
          <Dialog
            title="笔记还没保存"
            body={
              saveError
                ? "上次保存未能完成，文字仍保留在此处。可以重试保存，或放弃修改后离开。"
                : "保存后再离开，或继续编辑。"
            }
            initial={2}
            onCancel={() => setLeaving(false)}
            buttons={[
              {
                label: saveError ? "重试保存并离开" : "保存并离开",
                tone: "primary",
                run: () => void save(true),
              },
              { label: "放弃修改并离开", tone: "danger", run: onClose },
              { label: "继续编辑", run: () => setLeaving(false) },
            ]}
          />
        )}
      </AnimatePresence>
    </>
  );
}

import { useSyncExternalStore } from "react";
import { GAMES, type Game, type Tier } from "../data/games";

// Console-level state for the prototype: session, users, notifications, downloads, captures, library organisation.

export type Phase = "launching" | "launcher" | "launcher-login" | "mouse" | "failed" | "running";
export type Session = { game: Game; phase: Phase; foreground: boolean; startedAt: number; focusLost: boolean; recording: number | null };
export type User = { id: string; name: string; color: string; child: boolean; last: string; level: number };
export type NoticeKind = "trophy" | "download" | "update" | "capture" | "system" | "battery" | "limit";
export type Notice = { id: number; kind: NoticeKind; title: string; body: string; time: string; day: "今天" | "昨天" | "更早"; read: boolean; appid?: number; tier?: Tier; icon?: string };
export type Download = { appid: number; name: string; cover: string; source: string; totalGB: number; done: number; speed: number; paused: boolean; kind: "install" | "update"; version?: string };
export type Capture = { id: number; appid: number; src: string; kind: "image" | "video"; date: string; duration?: string };
export type PowerState = "on" | "sleeping" | "off" | "restarting" | "desktop";
export type Collection = { id: number; name: string; appids: number[] };

const find = (id: number) => GAMES.find((g) => g.appid === id)!;

const state = {
  v: 0,
  session: null as Session | null,
  users: [
    { id: "me", name: "玩家一号", color: "linear-gradient(135deg,#5b8def,#9b6bff)", child: false, last: "今天", level: 0 },
    { id: "family", name: "家人", color: "linear-gradient(135deg,#f59e6b,#ef5f8f)", child: true, last: "3 天前", level: 0 },
    { id: "guest", name: "访客", color: "linear-gradient(135deg,#6b7280,#374151)", child: false, last: "—", level: 0 },
  ] as User[],
  user: "me",
  notices: [] as Notice[],
  downloads: [
    { appid: 1174180, name: "Red Dead Redemption 2", cover: find(1174180).cover[0], source: "Epic", totalGB: 150, done: 0.32, speed: 48.2, paused: false, kind: "install" },
    { appid: 1593500, name: "God of War", cover: find(1593500).cover[0], source: "Steam", totalGB: 70, done: 0, speed: 0, paused: false, kind: "install" },
    { appid: 2807960, name: "战地风云 6", cover: find(2807960).cover[0], source: "Steam", totalGB: 2.4, done: 0, speed: 0, paused: false, kind: "update", version: "2.1.2.5" },
    { appid: 1030300, name: "Hollow Knight: Silksong", cover: find(1030300).cover[0], source: "Xbox", totalGB: 0.6, done: 0, speed: 0, paused: false, kind: "update", version: "1.0.30000" },
  ] as Download[],
  captures: [] as Capture[],
  collections: [
    { id: 1, name: "魂系与动作", appids: [1245620, 2358720, 1340990, 3489700] },
    { id: 2, name: "P 社大战略", appids: [3450310, 529340, 1158310] },
    { id: 3, name: "周末通关", appids: [2215430, 1593500, 1030300] },
  ] as Collection[],
  hidden: new Set<number>(),
  local: [] as Game[],
  online: true,
  failNext: null as null | "login" | "crash",
  power: "on" as PowerState,
  setupDone: localStorage.getItem("ms-setup") === "1",
};

let seq = 100;
const seed: Omit<Notice, "id">[] = [
  { kind: "trophy", title: "最后的誓言", body: "Ghost of Tsushima · 银奖杯", time: "21:42", day: "今天", read: false, appid: 2215430, tier: "silver" },
  { kind: "download", title: "下载完成", body: "Hades II · 11 GB · 可以开始游戏", time: "20:10", day: "今天", read: false, appid: 1145350 },
  { kind: "battery", title: "手柄电量低", body: "DualSense 剩余 15%，建议充电", time: "19:58", day: "今天", read: false },
  { kind: "update", title: "有可用更新", body: "战地风云 6 · 2.1.2.5 · 2.4 GB", time: "18:30", day: "今天", read: true, appid: 2807960 },
  { kind: "capture", title: "已保存截图", body: "艾尔登法环 · 相册", time: "23:12", day: "昨天", read: true, appid: 1245620 },
  { kind: "trophy", title: "白金奖杯", body: "艾尔登法环 · 已获得全部奖杯", time: "23:41", day: "更早", read: true, appid: 1245620, tier: "platinum" },
  { kind: "limit", title: "今日游玩时间已到", body: "家人 · 每日 1 小时上限", time: "20:00", day: "更早", read: true },
  { kind: "system", title: "Windows 更新已就绪", body: "将在下次关机时安装，不会打断游戏", time: "09:15", day: "更早", read: true },
];
state.notices = seed.map((n) => ({ ...n, id: seq++ }));
let cap = 1;
state.captures = [
  [1245620, 0, "image"], [1245620, 1, "video"], [2215430, 0, "image"], [2215430, 2, "image"], [1340990, 1, "image"],
  [2358720, 0, "video"], [2807960, 2, "image"], [1086940, 1, "image"], [1091500, 3, "image"], [3489700, 0, "image"],
].map(([id, i, kind]) => ({ id: cap++, appid: id as number, src: find(id as number).screens[i as number] ?? find(id as number).hero[0], kind: kind as Capture["kind"], date: `2026-09-${String(10 - (cap % 9)).padStart(2, "0")} 2${cap % 4}:1${cap % 6}`, duration: kind === "video" ? "0:30" : undefined }));

const subs = new Set<() => void>();
const emit = () => {
  state.v++;
  subs.forEach((s) => s());
};

export function useSystem() {
  useSyncExternalStore((cb) => (subs.add(cb), () => subs.delete(cb)), () => state.v);
  return state;
}

export const system = {
  get: () => state,
  // Session
  launch(game: Game) {
    const viaLauncher = game.source === "epic" || game.source === "xbox";
    state.session = { game, phase: viaLauncher ? "launcher" : "launching", foreground: true, startedAt: Date.now(), focusLost: false, recording: null };
    emit();
  },
  phase(p: Phase) {
    if (!state.session) return;
    state.session = { ...state.session, phase: p };
    emit();
  },
  foreground(v: boolean) {
    if (!state.session) return;
    state.session = { ...state.session, foreground: v, focusLost: false };
    emit();
  },
  focusLost(v: boolean) {
    if (!state.session) return;
    state.session = { ...state.session, focusLost: v };
    emit();
  },
  record(on: boolean) {
    if (!state.session) return;
    state.session = { ...state.session, recording: on ? Date.now() : null };
    emit();
  },
  close() {
    state.session = null;
    emit();
  },
  // Users
  setUser(id: string) { state.user = id; emit(); },
  addUser(name: string) {
    const id = `u${Date.now()}`;
    state.users = [...state.users.slice(0, -1), { id, name, color: "linear-gradient(135deg,#34d399,#3b82f6)", child: false, last: "刚刚", level: 1 }, state.users[state.users.length - 1]];
    state.user = id;
    emit();
  },
  // Notifications
  notify(n: Omit<Notice, "id" | "time" | "day" | "read">) {
    const d = new Date();
    state.notices = [{ ...n, id: seq++, time: `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`, day: "今天", read: false }, ...state.notices];
    emit();
  },
  readAll() { state.notices = state.notices.map((n) => ({ ...n, read: true })); emit(); },
  clearRead() { state.notices = state.notices.filter((n) => !n.read); emit(); },
  // Downloads
  togglePause(appid: number) { state.downloads = state.downloads.map((d) => (d.appid === appid ? { ...d, paused: !d.paused } : d)); emit(); },
  startUpdate(appid: number) {
    const d = state.downloads.find((x) => x.appid === appid);
    if (!d) return;
    state.downloads = [d, ...state.downloads.filter((x) => x !== d)];
    emit();
  },
  uninstall(appid: number) {
    uninstalled.add(appid);
    emit();
  },
  isUninstalled: (id: number) => uninstalled.has(id),
  // Captures
  capture(game: Game, kind: "image" | "video") {
    state.captures = [{ id: cap++, appid: game.appid, src: game.screens[(cap % Math.max(1, game.screens.length))] ?? game.hero[0], kind, date: "刚刚", duration: kind === "video" ? "0:42" : undefined }, ...state.captures];
    emit();
  },
  deleteCapture(id: number) { state.captures = state.captures.filter((c) => c.id !== id); emit(); },
  // Library organisation
  toggleHidden(id: number) { if (state.hidden.has(id)) state.hidden.delete(id); else state.hidden.add(id); emit(); },
  addToCollection(cid: number, appid: number) {
    state.collections = state.collections.map((c) => (c.id === cid ? { ...c, appids: c.appids.includes(appid) ? c.appids.filter((x) => x !== appid) : [...c.appids, appid] } : c));
    emit();
  },
  newCollection(name: string, appid?: number) {
    const id = Date.now();
    state.collections = [...state.collections, { id, name, appids: appid ? [appid] : [] }];
    emit();
    return id;
  },
  addLocal(g: Game) { state.local = [...state.local.filter((x) => x.appid !== g.appid), g]; emit(); },
  // Edge states / power
  setOnline(v: boolean) { state.online = v; emit(); },
  failNext(f: null | "login" | "crash") { state.failNext = f; emit(); },
  power(p: PowerState) { state.power = p; emit(); },
  finishSetup() { state.setupDone = true; localStorage.setItem("ms-setup", "1"); emit(); },
};
const uninstalled = new Set<number>();

// Download simulation: the head of the queue advances while online and not paused.
window.setInterval(() => {
  const head = state.downloads[0];
  if (!head || head.paused || !state.online) return;
  const step = head.kind === "update" ? 0.05 : 0.004;
  const done = Math.min(1, head.done + step);
  if (done >= 1) {
    state.downloads = state.downloads.slice(1);
    system.notify({ kind: head.kind === "update" ? "update" : "download", title: head.kind === "update" ? "更新完成" : "下载完成", body: `${head.name} · ${head.totalGB} GB`, appid: head.appid });
  } else state.downloads = [{ ...head, done, speed: 44 + Math.random() * 9 }, ...state.downloads.slice(1)];
  emit();
}, 1000);

export function activeUser() {
  return state.users.find((u) => u.id === state.user) ?? state.users[0];
}

export const fmtSession = (ms: number) => {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 3600)}:${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
};

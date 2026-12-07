import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseLaunchArgs, formatLaunchArgs } from '../src/lib/launchArgs.ts';
test('persisted launch arguments survive editing unrelated configuration', () => {
  const args = ['', 'C:\\My Mods\\', '--flag', 'a\\"b', 'two\\\\"quotes', '中文 路径\\\\', 'line\nbreak', 'plain\\path'];
  assert.deepEqual(parseLaunchArgs(formatLaunchArgs(args)), args);
});
test('quoted Windows paths, empty args and escaped quotes keep their boundaries', () => {
  assert.deepEqual(parseLaunchArgs('--mods "E:\\Games\\My Mods" "" --title "say \\"hi\\""'), ['--mods', 'E:\\Games\\My Mods', '', '--title', 'say "hi"']);
});

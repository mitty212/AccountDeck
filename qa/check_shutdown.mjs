import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const output = path.join(root, 'qa/output', 'shutdown-' + Date.now());
const workspace = path.join(output, 'workspace');
await mkdir(output, { recursive: true });
let phase = 'seed';
const sessions = new Map([1, 2, 3, 4].map(id => [id, 'fixture-session-' + id]));
const failures = [];
const verified = new Set();
const sockets = [];
const checks = [];
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const fixture = createServer((req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  const id = Number(url.pathname.split('/').at(-1));
  if (!sessions.has(id)) { res.writeHead(404).end(); return; }
  if (url.pathname.startsWith('/rotate/')) {
    sessions.set(id, 'fixture-updated-' + id);
    res.writeHead(200, { 'Set-Cookie': 'session=' + sessions.get(id) + '; Path=/; HttpOnly; SameSite=Lax' });
    res.end('updated');
    return;
  }
  const seed = phase === 'seed';
  if (seed) {
    res.setHeader('Set-Cookie', [
      'session=' + sessions.get(id) + '; Path=/; HttpOnly; SameSite=Lax',
      'persistent=fixture-persistent-' + id + '; Path=/; Max-Age=86400; SameSite=Lax',
    ]);
  } else {
    const cookies = new Map((req.headers.cookie || '').split('; ').map(part => {
      const equal = part.indexOf('='); return [part.slice(0, equal), part.slice(equal + 1)];
    }));
    if (cookies.get('session') !== sessions.get(id) || cookies.get('persistent') !== 'fixture-persistent-' + id) {
      failures.push('Profile ' + id + ' cookie check failed (session=' + (cookies.get('session') === sessions.get(id)) + ', persistent=' + (cookies.get('persistent') === 'fixture-persistent-' + id) + ')');
    } else verified.add(id);
  }
  res.writeHead(200, { 'Content-Type': 'text/html' });
  res.end(`<!doctype html><title>Loading</title><script>
    (async () => {
      const id = ${id}, seed = ${seed};
      const expected = 'fixture-storage-' + id;
      const db = await new Promise((resolve, reject) => {
        const request = indexedDB.open('shutdown-fixture', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('values');
        request.onsuccess = () => resolve(request.result);
        request.onerror = reject;
      });
      if (seed) {
        localStorage.setItem('profile', expected);
        for (let i = 0; i < 100; i++) document.cookie = 'persistent_' + i + '=' + 'x'.repeat(64) + '; Max-Age=86400; Path=/';
        await new Promise((resolve, reject) => {
          const transaction = db.transaction('values', 'readwrite');
          transaction.objectStore('values').put(expected, 'profile');
          transaction.oncomplete = resolve;
          transaction.onerror = reject;
        });
      } else {
        const value = await new Promise((resolve, reject) => {
          const request = db.transaction('values').objectStore('values').get('profile');
          request.onsuccess = () => resolve(request.result); request.onerror = reject;
        });
        if (localStorage.getItem('profile') !== expected || value !== expected) throw Error('Storage mismatch');
      }
      document.title = 'READY-' + id;
    })().catch(() => document.title = 'FAILED');
  </script>`);
});
await new Promise(resolve => fixture.listen(0, '127.0.0.1', resolve));
const origin = 'http://127.0.0.1:' + fixture.address().port;
const base = 20000 + Math.floor(Math.random() * 9500);
const profilePort = id => base + Number.parseInt(id.slice(0, 8), 16) % 10000 + 1;
const executable = path.join(root, 'target/debug/accountdeck.exe');
let child;
let exited;
let shell;

async function connect(port, match) {
  for (let attempt = 0; attempt < 150; attempt++) {
    try {
      const targets = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json();
      const target = targets.find(match);
      if (!target) { await delay(100); continue; }
      const socket = new WebSocket(target.webSocketDebuggerUrl);
      await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
      sockets.push(socket);
      let sequence = 0;
      const pending = new Map();
      socket.onmessage = event => {
        const message = JSON.parse(event.data);
        const callback = pending.get(message.id);
        if (!callback) return;
        pending.delete(message.id);
        if (message.error) callback.reject(Error(message.error.message));
        else callback.resolve(message.result);
      };
      socket.onclose = () => { for (const callback of pending.values()) callback.reject(Error('Browser closed')); };
      return expression => new Promise((resolve, reject) => {
        const id = ++sequence;
        const timer = setTimeout(() => { pending.delete(id); reject(Error('Debugger timed out')); }, 8000);
        pending.set(id, {
          resolve: result => {
            clearTimeout(timer);
            if (result.exceptionDetails) reject(Error(result.exceptionDetails.exception?.description || 'Script failed'));
            else resolve(result.result.value);
          },
          reject: error => { clearTimeout(timer); reject(error); },
        });
        socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true } }));
      });
    } catch { await delay(100); }
  }
  throw Error('Missing application test browser');
}

async function wait(evaluate, expression, timeout = 20000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (failures.length) throw Error(failures.join('\n'));
    if (await evaluate(expression)) return;
    await delay(100);
  }
  throw Error('Condition timeout: ' + expression);
}

async function launch(slow) {
  child = spawn(executable, ['--data-dir', workspace], {
    windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, ACCOUNTDECK_QA_CDP_BASE: String(base), ACCOUNTDECK_QA_SNAPSHOT_DELAY_MS: slow ? '13000' : '0' },
  });
  child.stderr.on('data', data => process.stderr.write(data));
  exited = once(child, 'exit');
  shell = await connect(base, target => target.title === 'AccountDeck');
  await wait(shell, 'state.version === "0.6.2"');
}

function closeNativeWindow(pid) {
  const script = `import ctypes,sys
from ctypes import wintypes
user=ctypes.WinDLL('user32',use_last_error=True)
user.PostMessageW.argtypes=[wintypes.HWND,wintypes.UINT,wintypes.WPARAM,wintypes.LPARAM]
callback_type=ctypes.WINFUNCTYPE(wintypes.BOOL,wintypes.HWND,wintypes.LPARAM)
user.IsWindowVisible.argtypes=[wintypes.HWND]
user.GetWindowThreadProcessId.argtypes=[wintypes.HWND,ctypes.POINTER(wintypes.DWORD)]
user.EnumWindows.argtypes=[callback_type,wintypes.LPARAM]
count=0
@callback_type
def visit(hwnd,param):
 global count
 process=wintypes.DWORD()
 user.GetWindowThreadProcessId(hwnd,ctypes.byref(process))
 if process.value==int(sys.argv[1]) and user.IsWindowVisible(hwnd):
  user.PostMessageW(hwnd,0x0010,0,0)
  count+=1
 return True
user.EnumWindows(visit,0)
assert count>0,'Missing test window'
`;
  execFileSync('python', ['-c', script, String(pid)]);
}

async function cleanShutdown() {
  const script = 'import sys,json;from pathlib import Path;sys.path.insert(0,str(Path("qa").resolve()));from check_persistence import wait_for_clean_browser_shutdown;print(json.dumps(wait_for_clean_browser_shutdown(Path(sys.argv[1]),Path(sys.argv[2]))))';
  const result = JSON.parse(execFileSync('python', ['-c', script, workspace, output], { cwd: root, encoding: 'utf8' }));
  assert(result.clean_browser_shutdown, 'Each restart needs complete browser shutdown');
}

try {
  const started = Date.now();
  await launch(true);
  const profiles = [];
  const pages = [];
  for (const id of sessions.keys()) {
    await shell('send(' + JSON.stringify({ op: 'add', name: 'Shutdown fixture ' + id, url: origin + '/profile/' + id }) + ')');
    await wait(shell, 'state.accounts.length===' + id);
    const profile = await shell('state.active');
    profiles.push(profile);
    const page = await connect(profilePort(profile), target => target.url.startsWith(origin));
    pages.push(page);
    await wait(page, 'document.title===' + JSON.stringify('READY-' + id));
  }
  // Let a real periodic capture start, then change a session before requesting the final save.
  await delay(Math.max(0, 33500 - (Date.now() - started)));
  await pages[0]('fetch("/rotate/1").then(response=>response.text())');
  await shell('window.qaHeartbeats=0;setInterval(()=>window.qaHeartbeats++,25);true');
  const closeStarted = Date.now();
  closeNativeWindow(child.pid);
  await wait(shell, 'state.closing===true');
  await delay(11000);
  assert.equal(child.exitCode, null, 'The deliberate slow final save should still be running');
  assert.equal(await shell('state.closing'), true, 'Closing must continue past the former ten-second cutoff');
  assert((await shell('window.qaHeartbeats')) > 100, 'Background saving must leave the interface responsive');
  assert(!(await shell('document.getElementById("toast").textContent')).includes('taking too long'));
  checks.push('slow-save-keeps-closing-and-the-interface-responsive-past-ten-seconds');
  const exit = await Promise.race([exited, delay(35000).then(() => { throw Error('Final session save did not close the app'); })]);
  assert.equal(exit[0], 0);
  const closeMilliseconds = Date.now() - closeStarted;
  await cleanShutdown();
  checks.push('native-window-close-finishes-automatically-after-all-writes');
  for (const id of profiles) {
    const file = path.join(workspace, 'profiles', id, 'session.dpapi');
    assert((await stat(file)).size < 8192, 'Only session cookies belong in the extra encrypted snapshot');
    const data = await readFile(file);
    assert(!data.includes(Buffer.from('fixture-session-')) && !data.includes(Buffer.from('fixture-updated-')));
  }
  checks.push('small-encrypted-snapshots-exclude-durable-browser-cookies');

  phase = 'verify';
  await launch(false);
  for (let index = 0; index < profiles.length; index++) {
    await shell('send(' + JSON.stringify({ op: 'switch', id: profiles[index] }) + ')');
    const page = await connect(profilePort(profiles[index]), target => target.url.startsWith(origin));
    await wait(page, 'document.title===' + JSON.stringify('READY-' + (index + 1)));
  }
  assert.equal(verified.size, profiles.length);
  assert.deepEqual(failures, []);
  checks.push('latest-HttpOnly-cookie-localStorage-and-IndexedDB-survive-complete-restart-in-every-profile');
  const quitStarted = Date.now();
  await shell('send({op:"quit"})');
  const quit = await Promise.race([exited, delay(15000).then(() => { throw Error('Ordinary app quit did not finish'); })]);
  assert.equal(quit[0], 0);
  const ordinaryQuitMilliseconds = Date.now() - quitStarted;
  await cleanShutdown();
  checks.push('ordinary-quit-shares-the-successful-native-close-save-path');

  // Reproduce an older workspace without a cookie database, and a newer database
  // whose value must take precedence over a stale durable-cookie backup.
  const legacy = `import ctypes,json,sys,time
from ctypes import wintypes
from pathlib import Path
class Blob(ctypes.Structure):
 _fields_=[('size',wintypes.DWORD),('data',ctypes.POINTER(ctypes.c_ubyte))]
crypto=ctypes.WinDLL('crypt32',use_last_error=True)
crypto.CryptUnprotectData.argtypes=[ctypes.POINTER(Blob),ctypes.c_void_p,ctypes.c_void_p,ctypes.c_void_p,ctypes.c_void_p,wintypes.DWORD,ctypes.POINTER(Blob)]
crypto.CryptProtectData.argtypes=[ctypes.POINTER(Blob),ctypes.c_void_p,ctypes.c_void_p,ctypes.c_void_p,ctypes.c_void_p,wintypes.DWORD,ctypes.POINTER(Blob)]
kernel=ctypes.WinDLL('kernel32');kernel.LocalFree.argtypes=[ctypes.c_void_p]
def transform(data,decrypt):
 buffer=(ctypes.c_ubyte*len(data)).from_buffer_copy(data)
 source=Blob(len(data),buffer);out=Blob()
 fn=crypto.CryptUnprotectData if decrypt else crypto.CryptProtectData
 assert fn(ctypes.byref(source),None,None,None,None,1,ctypes.byref(out))
 result=ctypes.string_at(out.data,out.size);kernel.LocalFree(out.data);return result
workspace=Path(sys.argv[1]).resolve();qa=Path('qa/output').resolve()
assert workspace.is_relative_to(qa)
magic=b'AccountDeck cookies v1\\0'
for index,profile in enumerate(sys.argv[2:]):
 directory=(workspace/'profiles'/profile).resolve();assert directory.is_relative_to(workspace)
 path=directory/'session.dpapi';raw=path.read_bytes();assert raw.startswith(magic)
 snapshot=json.loads(transform(raw[len(magic):],True))
 snapshot['cookies'].append(dict(name='persistent',value='fixture-persistent-1' if index==0 else 'stale-backup',domain='127.0.0.1',path='/',http_only=False,secure=False,same_site=1,expires=time.time()+86400,session=False))
 path.write_bytes(magic+transform(json.dumps(snapshot).encode(),False))
 if index==0:
  db=directory/'webview/EBWebView/Default/Network/Cookies'
  assert db.exists()
  for suffix in ('','-journal','-wal','-shm'):
   file=Path(str(db)+suffix);assert file.resolve().is_relative_to(directory);file.unlink(missing_ok=True)
`;
  execFileSync('python', ['-c', legacy, workspace, profiles[0], profiles[1]], { cwd: root });
  verified.clear();
  await launch(false);
  for (let index = 0; index < profiles.length; index++) {
    await shell('send(' + JSON.stringify({ op: 'switch', id: profiles[index] }) + ')');
    const page = await connect(profilePort(profiles[index]), target => target.url.startsWith(origin));
    await wait(page, 'document.title===' + JSON.stringify('READY-' + (index + 1)));
  }
  assert.equal(verified.size, profiles.length);
  assert.deepEqual(failures, []);
  await shell('send({op:"quit"})');
  const migrated = await Promise.race([exited, delay(15000).then(() => { throw Error('Migration check did not quit'); })]);
  assert.equal(migrated[0], 0);
  await cleanShutdown();
  checks.push('legacy-backup-recovery-when-cookie-database-is-missing-and-newer-cookie-database-is-preserved');
  const summary = { passed: true, checks, profiles: profiles.length, closeMilliseconds, ordinaryQuitMilliseconds, output };
  await writeFile(path.join(output, 'summary.json'), JSON.stringify(summary, null, 2));
  console.log(JSON.stringify(summary));
} finally {
  for (const socket of sockets) socket.close();
  if (child && child.exitCode === null) { child.kill(); await exited; }
  fixture.closeAllConnections();
  await new Promise(resolve => fixture.close(resolve));
}

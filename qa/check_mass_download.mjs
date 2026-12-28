import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const output = path.join(root, 'qa', 'output', 'mass-' + Date.now());
const workspace = path.join(output, 'workspace');
const destination = path.join(output, 'reports');
await mkdir(output, { recursive: true });

const accounts = new Map([1, 2].map(id => [id, {
  id, token: String(id).repeat(32), cookie: 'fixture-' + id + '-0',
  rotation: 0, unauthorized: false, rows: [], triggers: [], downloads: [], nameSuffix: ''
}]));
const problems = [];
let rowId = 100;
let origin;
let apiOrigin;
const json = (res, payload, status = 200) => {
  res.writeHead(status, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify(payload));
};
const good = data => ({ status_code: 1000, data });
const orderQueue = 'order_activities';
const inventoryQueue = 'inventory_product_activities';

const web = createServer((req, res) => {
  const url = new URL(req.url, origin);
  if (url.pathname.startsWith('/sign-in/')) {
    const account = accounts.get(Number(url.pathname.split('/').pop()));
    if (!account) { res.writeHead(404).end(); return; }
    res.setHeader('Set-Cookie', '_marketplace_central_session=' + account.cookie + '; Path=/; HttpOnly; SameSite=Lax');
    res.setHeader('Content-Type', 'text/html');
    res.end(`<!doctype html><title>OMS fixture</title><script>${account.id === 1 ? 'localStorage' : 'sessionStorage'}.setItem('userData',${JSON.stringify(JSON.stringify({ id: account.id, clientToken: account.token, api_key: '0'.repeat(32) }))});location.replace('/dashboard')</script>`);
    return;
  }
  if (url.pathname.startsWith('/files/')) {
    assert.equal(req.headers.cookie, undefined, 'File storage must receive no cookie');
    assert.equal(req.headers['api-token'], undefined, 'File storage must receive no API token');
    assert.equal(req.headers.authorization, undefined, 'File storage must receive no authorization');
    assert.equal(req.headers.origin, undefined, 'File storage request must be separate from the OMS browser');
    const account = accounts.get(Number(url.pathname.split('/')[2]));
    const name = decodeURIComponent(url.pathname.split('/').at(-1));
    const row = account.rows.find(row => row.name === name);
    assert(row && row.polls >= (row.key === 'wsl' ? 6 : 2), 'Storage was requested before the export completed');
    account.downloads.push(name);
    const file = Buffer.from('fixture report ' + account.id + ' ' + name);
    res.writeHead(200, { 'Content-Type': 'application/octet-stream', 'Content-Length': file.length });
    res.end(file);
    return;
  }
  res.setHeader('Content-Type', 'text/html');
  res.end('<!doctype html><title>OMS fixture</title><p>OMS fixture</p>');
});
const api = createServer((req, res) => {
  try {
    const url = new URL(req.url, apiOrigin);
    res.setHeader('Access-Control-Allow-Origin', origin);
    res.setHeader('Access-Control-Allow-Credentials', 'true');
    res.setHeader('Access-Control-Allow-Headers', 'api-token, x-language, cache-control, pragma, accept, content-type');
    res.setHeader('Access-Control-Allow-Methods', 'GET, OPTIONS');
    if (req.method === 'OPTIONS') { res.writeHead(204).end(); return; }
    if (req.headers['api-token'] === undefined && req.url === '/favicon.ico') { res.writeHead(404).end(); return; }
    const account = [...accounts.values()].find(a => a.token === req.headers['api-token']);
    if (!account || account.unauthorized) {
      if (account) account.authFailures = (account.authFailures || 0) + 1;
      json(res, { status_code: 1100 }, 401);
      return;
    }
    assert.equal(req.headers.origin, origin);
    assert.equal(req.headers['x-language'], 'en');
    assert.match(req.headers.cookie || '', new RegExp('_marketplace_central_session=' + account.cookie + '(;|$)'));
    account.cookie = 'fixture-' + account.id + '-' + ++account.rotation;
    res.setHeader('Set-Cookie', '_marketplace_central_session=' + account.cookie + '; Path=/; HttpOnly; SameSite=Lax');
    const p = url.searchParams;
    const selectedStores = account.id === 2 ? [108, 110] : [108, 109, 110];
    const route = url.pathname.replace('/api3/v1', '');
    const table = ['/bulk_activities', '/orders/pending_orders_summary', '/orders/unsynced_orders', '/consignments'].includes(route);
    assert.equal(req.headers.accept, table ? 'application/vnd.api+json' : 'application/json');
    assert.equal(req.headers['content-type'], req.headers.accept);
    if (route === '/seller_marketplaces') {
      assert.equal(p.get('filter[type]'), 'all_stores');
      assert.equal(p.get('include'), 'marketplace');
      return json(res, good([108, 109, 110].map(id => ({ id: String(id), attributes: { name: 'Store ' + id + account.nameSuffix } }))));
    }
    if (route === '/warehouses') {
      assert.equal(p.get('all_warehouses'), 'true');
      return json(res, good([1, 23].map(id => ({ id: String(id), attributes: { name: 'Warehouse ' + id + account.nameSuffix } }))));
    }
    if (route === '/bulk_activities') {
      const queue = p.get('filter[activity_type]');
      const size = Number(p.get('page[size]'));
      assert([10, 15, 25].includes(size));
      account.rows.filter(row => row.queue === queue).forEach(row => row.polls++);
      const data = [...accounts.values()].flatMap(a => a.rows).filter(row => row.queue === queue)
        .sort((a, b) => b.id - a.id).slice(0, size).map(row => {
          const completed = row.polls >= (row.key === 'wsl' ? 6 : 2);
          const percentage = row.key !== 'wsl' || row.polls >= 4 ? 100 :
            row.polls >= 2 ? '62' : 0;
          return { id: String(row.id), attributes: {
            user_id: row.user, action_name: row.action, file_name: row.key === 'wsl' ? '' : row.name,
            status: completed ? 'Completed' : row.key === 'wsl' ? 'Pending' : 'Inprocess',
            completed_at: '2026-12-22T12:00:00+07:00',
            progress_status: { percentage },
            download_url: completed ? origin + '/files/' + row.user + '/' + encodeURIComponent(row.name) : '',
            job_id: completed ? null : 'fixture-job',
          } };
        });
      return json(res, good(data));
    }
    if (route === '/orders/pending_orders_summary' || route === '/orders/unsynced_orders') {
      assert.deepEqual([...p].filter(([key]) => key.startsWith('filter[seller_marketplace_id]['))
        .map(([, id]) => Number(id)), selectedStores);
      assert.equal(p.get('page[size]'), '1');
      if (route.endsWith('pending_orders_summary')) assert.match(p.get('filter[order_date]'), /^\d{8},\d{8}$/);
      else assert(!p.has('filter[order_date]'));
      return json(res, { ...good([{ id: '1' }]), meta: { total_count: 1 } });
    }
    if (route === '/consignments') {
      assert.equal(p.get('filter[warehouse_id][0]'), '1');
      assert(['approve', 'in_transit'].includes(p.get('filter[state]')));
      if (p.get('filter[state]') === 'approve' && account.id === 2) return json(res, { status_code: 1200, data: [] });
      return json(res, good([{ id: '1' }]));
    }
    const definitions = {
      '/inventory_products/get_wsl_data': ['wsl', inventoryQueue, 'WSL export', 'xls'],
      '/reports/download_orders_report': ['new_orders', orderQueue, 'New Order Export', 'xlsx'],
      '/reports/download_unsync_orders_report': ['unsynced', orderQueue, 'Unsync Order Export', 'xls'],
      '/reports/download_inbound_consignments_export': [p.get('state'), inventoryQueue, 'Inbound Consignment Report', 'xls'],
    };
    const definition = definitions[route];
    assert(definition, 'Unexpected OMS route: ' + route);
    const [key, queue, action, extension] = definition;
    if (key === 'wsl') {
      assert.equal(p.get('filter[warehouse_id][0]'), '1');
      assert(!p.has('filter[warehouse_id]'));
    } else if (queue === orderQueue) {
      assert.equal(p.get('filter[seller_marketplace_id]'), selectedStores.join(','));
      assert.equal(p.get('order_ids'), 'all');
      assert(!p.has('filter[flash_promo]'));
      if (key === 'new_orders') assert.equal(p.get('state'), 'new');
      else assert(!p.has('filter[order_date]') && !p.has('state'));
    } else {
      assert.equal(p.get('filter[state]'), key);
      assert.equal(p.get('filter[warehouse_id]'), '1');
      assert.equal(p.get('consignment_ids'), 'all');
      if (account.id === 1 && key === 'in_transit') {
        assert(account.rows.some(row => row.key === 'approve' && row.polls > 0), 'In-Process must be claimed first');
      }
    }
    const id = ++rowId;
    account.triggers.push(key);
    account.rows.push({ id, user: account.id, key, queue, action, polls: 0,
      name: `fixture report ${account.id} ${id} ${key}.${extension}` });
    json(res, { status_code: 1000, request_id: null });
  } catch (error) {
    problems.push(error.message);
    json(res, { status_code: 5000 }, 400);
  }
});

async function listen(server) {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return 'http://127.0.0.1:' + server.address().port;
}
origin = await listen(web);
apiOrigin = await listen(api);
const base = 20000 + Math.floor(Math.random() * 9500);
const profilePort = id => base + Number.parseInt(id.slice(0, 8), 16) % 10000 + 1;
const servers = [web, api];
const sockets = [];
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
let child;

async function connect(port, match) {
  for (let i = 0; i < 150; i++) {
    try {
      const tabs = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json();
      const target = tabs.find(match);
      if (!target) { await delay(100); continue; }
      const ws = new WebSocket(target.webSocketDebuggerUrl);
      await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
      sockets.push(ws);
      let id = 0;
      const pending = new Map();
      ws.onmessage = e => {
        const msg = JSON.parse(e.data);
        const waiter = pending.get(msg.id);
        if (!waiter) return;
        pending.delete(msg.id);
        if (msg.error) waiter.reject(Error(msg.error.message));
        else waiter.resolve(msg.result);
      };
      ws.onclose = () => { for (const call of pending.values()) call.reject(Error('Debugger closed')); };
      return expression => new Promise((resolve, reject) => {
        const key = ++id;
        const timer = setTimeout(() => { pending.delete(key); reject(Error('Script timeout: ' + expression.slice(0,125))); }, 8000);
        pending.set(key, {
          resolve: result => {
            clearTimeout(timer);
            if (result.exceptionDetails) reject(Error(result.exceptionDetails.exception?.description || 'Script error'));
            else resolve(result.result.value);
          },
          reject: error => { clearTimeout(timer); reject(error); },
        });
        ws.send(JSON.stringify({ id: key, method: 'Runtime.evaluate', params: {
          expression, returnByValue: true, awaitPromise: true, userGesture: true
        } }));
      });
    } catch { await delay(100); }
  }
  throw Error('Missing test browser target on port ' + port);
}

async function wait(evaluate, expression, ms = 18000) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (await evaluate(expression)) return;
    if (problems.length) throw Error(problems.join('\n'));
    await delay(125);
  }
  throw Error('Condition timeout: ' + expression);
}

const checks = [];
let shell;
try {
  child = spawn(path.join(root, 'target/debug/accountdeck.exe'), ['--data-dir', workspace], {
    windowsHide: true,
    env: { ...process.env, ACCOUNTDECK_QA_CDP_BASE: String(base),
      ACCOUNTDECK_QA_MASS_ORIGIN: origin, ACCOUNTDECK_QA_MASS_API: apiOrigin },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const messages = [];
  child.stderr?.on('data', data => messages.push(String(data)));
  child.on('exit', (code, signal) => console.log('QA process exited', code, signal, messages.join('')));
  shell = await connect(base, tab => tab.title === 'AccountDeck');
  await wait(shell, 'state.version==="0.6.2" && typeof window.updateMassDownload==="function"');
  assert.equal(await shell('document.getElementById("massDownload").classList.contains("hidden")'), true);
  await wait(shell, 'document.querySelector(".deck-logo").naturalWidth > 0');
  const profiles = [];
  for (const id of [1, 2]) {
    await shell(`send({op:'add',name:'OMS ${id}',url:${JSON.stringify(origin)}})`);
    await wait(shell, 'state.mass.profiles.length===' + id);
    const profile = await shell('state.active');
    profiles.push(profile);
    const page = await connect(profilePort(profile), t => t.url.startsWith(origin));
    await page(`location.href=${JSON.stringify(origin + '/sign-in/' + id)};true`);
  }
  await wait(shell, 'state.mass.profiles.every(p=>p.signed_in===true)');
  await shell('document.getElementById("massDownload").click()');
  await wait(shell, 'modalKind==="mass"');
  await shell('document.getElementById("massLookup").click()');
  await wait(shell, 'state.mass.profiles[1].status?.warehouses?.length===2&&!state.mass.profiles[1].running&&!state.mass.profiles[1].queued');
  assert.equal(await shell('document.querySelector("#mass_warehouses option").textContent'), 'Warehouse 1');
  checks.push('reuse-the-signed-in-tab-including-tab-local-session-storage');
  assert.equal(await shell('document.getElementById("massLookup").textContent'), 'Refresh status');
  accounts.get(2).nameSuffix = ' refreshed';
  assert.equal(await shell('document.getElementById("massLookup").click();document.getElementById("massLookup").textContent'), 'Refreshing…');
  await wait(shell, 'state.mass.profiles[1].status?.warehouses?.[0]?.name==="Warehouse 1 refreshed"&&!state.mass.profiles[1].running');
  assert.equal(await shell('document.querySelector("#mass_warehouses option").textContent'), 'Warehouse 1 refreshed');
  assert.equal(await shell('state.mass.profiles[1].status.stores[0].name'), 'Store 108 refreshed');
  assert.equal(accounts.get(2).triggers.length, 0);
  checks.push('refresh-status-rechecks-sign-in-and-reloads-store-and-warehouse-names-without-exporting');
  const searchStores = value => shell(`(() => {
    const search = document.getElementById("massStoreSearch");
    search.value = ${JSON.stringify(value)};
    search.dispatchEvent(new Event("input", { bubbles: true }));
    return [...document.querySelectorAll("#mass_stores input")].map(input => [input.value, input.checked]);
  })()`);
  assert.deepEqual(await searchStores('store 108'), [['108', true]]);
  await shell('document.querySelector("#mass_stores input").click()');
  assert.deepEqual(await searchStores('109'), [['109', true]]);
  await shell('document.querySelector("#mass_stores input").click()');
  assert.deepEqual(await searchStores('108'), [['108', false]]);
  await shell('document.querySelector("#mass_stores input").click()');
  assert.deepEqual(await searchStores('no matching fixture store'), []);
  await shell('[...document.querySelectorAll("#modal button")].find(b=>b.textContent==="Save settings").click()');
  await wait(shell, 'JSON.stringify(state.mass.profiles[1].config.stores)==="[108,110]"');
  assert.deepEqual(await searchStores(''), [['108', true], ['109', false], ['110', true]]);
  checks.push('store-checklist-preserves-multiple-selections-across-searches-and-saves-them');
  await shell(`(() => {
    const receive = window.receiveState;
    window.qaCompileLabels = new Set();
    window.receiveState = (next) => {
      receive(next);
      for (const value of document.querySelectorAll('#massTasks .mass-task span:last-child')) {
        window.qaCompileLabels.add(value.textContent);
      }
    };
  })()`);

  await shell(`send({op:'download_rule_save',value:'fixture report',directory:${JSON.stringify(destination)}});send({op:'download_conditional',enabled:true})`);
  await wait(shell, 'state.downloads.conditional_enabled===true');
  await shell(`send({op:'mass_run_selected',ids:${JSON.stringify(profiles)}})`);
  await wait(shell, 'state.download_items.filter(d=>d.status==="complete").length===9', 30000);
  await wait(shell, 'state.mass.profiles.every(p=>!p.running && !p.queued)');
  assert.deepEqual(accounts.get(1).triggers, ['wsl', 'new_orders', 'unsynced', 'approve', 'in_transit']);
  assert.deepEqual(accounts.get(2).triggers, ['wsl', 'new_orders', 'unsynced', 'in_transit']);
  for (const account of accounts.values()) {
    assert(account.rotation > 10);
    for (const name of account.downloads) {
      assert.equal(await readFile(path.join(destination, name), 'utf8'), 'fixture report ' + account.id + ' ' + name);
    }
  }
  assert.equal((await readdir(destination)).length, 9);
  const compileLabels = await shell('[...window.qaCompileLabels]');
  for (const percent of [0, 62, 100]) assert(compileLabels.includes('Compiling · ' + percent + '%'), compileLabels.join(', '));
  checks.push('compiling-percent-updates-from-zero-through-100-without-ending-the-job-early');

  assert((await shell('state.mass.profiles.find(p=>p.name==="OMS 2").status.message')).includes('1 skipped'));
  checks.push('isolated-cookie-rotation-cross-origin-api-paired-inbound-and-nine-original-files');
  checks.push('first-match-download-routing-without-cookie-or-token-on-storage');

  await shell(`send({op:'mass_save',id:${JSON.stringify(profiles[0])},config:{reports:['unsynced'],interval_minutes:1}})`);
  await wait(shell, 'state.mass.profiles[0].config.interval_minutes===1');
  await wait(shell, 'state.download_items.filter(d=>d.status==="complete").length===10', 75000);
  await wait(shell, 'state.mass.profiles.every(p=>!p.running && !p.queued)');
  assert.equal(accounts.get(1).triggers.at(-1), 'unsynced');
  await shell(`send({op:'mass_save',id:${JSON.stringify(profiles[0])},config:{reports:['unsynced'],interval_minutes:0}})`);
  checks.push('one-minute-interval-starts-a-real-background-run');
  accounts.get(2).unauthorized = true;
  await shell(`send({op:'mass_run',id:${JSON.stringify(profiles[1])}})`);
  await wait(shell, 'state.mass.profiles[1].status.paused===true');
  assert.equal(accounts.get(2).authFailures, 1);
  checks.push('unauthorized-request-stops-and-pauses-without-retry');
  assert.equal(await shell('state.mass.profiles[1].signed_in'), false);
  assert.equal(await shell('state.mass.profiles[1].status.stores.length+state.mass.profiles[1].status.warehouses.length'), 0);
  const beforeRefresh = accounts.get(2).triggers.length;
  accounts.get(2).unauthorized = false;
  accounts.get(2).nameSuffix = ' signed-in';
  await shell('document.getElementById("massLookup").click()');
  await wait(shell, 'state.mass.profiles[1].signed_in===true&&state.mass.profiles[1].status.paused===false&&state.mass.profiles[1].status.stores[0]?.name==="Store 108 signed-in"&&!state.mass.profiles[1].running');
  assert.equal(accounts.get(2).triggers.length, beforeRefresh);
  checks.push('refresh-status-recovers-a-renewed-sign-in-and-clears-expired-session-state');
  const saved = JSON.parse(await readFile(path.join(workspace, 'accounts.json'), 'utf8'));
  assert.deepEqual(saved.mass_download[profiles[0]].reports, ['unsynced']);
  assert(!JSON.stringify(saved).includes(accounts.get(1).token));
  checks.push('persist-configuration-without-session-tokens');
  const exit = once(child, 'exit');
  await shell('send({op:"quit"})');
  await exit;
  const result = { passed: true, checks, output };
  await writeFile(path.join(output, 'summary.json'), JSON.stringify(result, null, 2));
  console.log(result);
} catch (error) {
  let diagnostics;
  try { diagnostics = shell ? await shell('({mass:state.mass,downloads:state.download_items})') : undefined; } catch {}
  await writeFile(path.join(output, 'failure.json'), JSON.stringify({ error: error.stack, problems, checks, diagnostics, exitCode: child?.exitCode, rows: [...accounts.values()].map(({id,rotation,triggers,downloads})=>({id,rotation,triggers,downloads})) }, null, 2));
  throw error;
} finally {
  for (const socket of sockets) socket.close();
  if (child?.exitCode === null) child.kill();
  for (const server of servers) server.close();
}

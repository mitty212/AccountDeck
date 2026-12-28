import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const output = path.join(root, 'qa/output', 'lazada-' + Date.now());
const workspace = path.join(output, 'workspace');
const destination = path.join(output, 'reports');
const allocationFolder = path.join(output, 'allocation');
await mkdir(output, { recursive: true });
const workbook = execFileSync('python', ['-c', `import io,sys,zipfile
b=io.BytesIO()
with zipfile.ZipFile(b,'w',zipfile.ZIP_DEFLATED) as z:
 z.writestr('[Content_Types].xml','<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>')
 z.writestr('_rels/.rels','<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>')
 z.writestr('xl/workbook.xml','<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Fixture" sheetId="1" r:id="rId1"/></sheets></workbook>')
 z.writestr('xl/_rels/workbook.xml.rels','<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
 z.writestr('xl/worksheets/sheet1.xml','<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Fixture report</t></is></c></row></sheetData></worksheet>')
sys.stdout.buffer.write(b.getvalue())`]);
const keys = ['01_fulfilment_sku', '02_platform_product', '03_multi_stock_allocation', '04_realtime_inventory', '05_inventory_aging'];
const names = ['fulfillment-product-export', 'platform-sku-export', 'multichannal-rule-export', 'oic-real-time-inv-all-export', 'oic-aging-report-export'];
const triggers = [
  '/lazada/fbl/fulfilmentProduct/downloadFulfilmentProduct',
  '/lazada/fbl/platformProduct/downloadPlatformProduct',
  '/webapi/multichannel-inventory/exportChannelRule',
  '/webapi/inventory/getRealTimeInvExport',
  '/webapi/oic-inventory-aging/exportOicInventoryAging',
];
const accounts = new Map([1, 2, 3].map(id => [id, {
  id, cookie: `fixture-${id}-0`, rotation: 0, triggers: [], tasks: [], downloads: [],
  health: { aic: 0, bms: 0 }, mode: '', unauthorized: 0, active: 0, nameSuffix: '',
}]));
const problems = [];
const servers = [];
const sockets = [];
const checks = [];
let taskId = 100;
let origin;
let loginRedirects = 0;
let maxConcurrentProfiles = 0;
const json = (res, value, status = 200) => {
  res.writeHead(status, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify(value));
};

async function listen(handler) {
  const server = createServer(handler);
  servers.push(server);
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return 'http://127.0.0.1:' + server.address().port;
}

origin = await listen((req, res) => {
  const url = new URL(req.url, origin);
  if (url.pathname.startsWith('/sign-in/')) {
    const account = accounts.get(Number(url.pathname.split('/').at(-1)));
    account.cookie = `fixture-${account.id}-0`;
    res.setHeader('Set-Cookie', [`SCMSESSID=${account.cookie}; Path=/; HttpOnly; SameSite=Lax`, 'SCMLOCALE=vi_VN; Path=/; SameSite=Lax']);
  }
  if (url.pathname === '/login-trap') loginRedirects++;
  res.writeHead(200, { 'Content-Type': 'text/html' });
  res.end('<!doctype html><title>Lazada fixture</title><p>Signed-in BMS fixture</p>');
});

function backend(backendName) {
  return (req, res) => {
    try {
      const url = new URL(req.url, origin);
      const account = [...accounts.values()].find(account => (req.headers.cookie || '').split('; ').includes('SCMSESSID=' + account.cookie));
      assert(account, 'Every API and binary request needs the correct profile HttpOnly cookie');
      assert.equal(req.method, 'GET');
      assert.equal(req.headers.origin, origin);
      assert.equal(req.headers.referer, origin + '/');
      assert.match(req.headers['user-agent'], /Mozilla/);
      assert.equal(req.headers.accept, url.pathname.endsWith('/getDownloadFile') ? '*/*' : 'application/json');
      assert(!req.headers.cookie.includes('JSESSIONID=ignored'), 'Stateless cookies must be ignored');
      assert(!req.headers.cookie.includes('XSRF-TOKEN=deleted'), 'Deleted cookies must be ignored');
      if (account.mode === '401' || account.mode === 'redirect') {
        account.unauthorized++;
        if (account.mode === 'redirect') res.writeHead(302, { Location: origin + '/login-trap' }).end();
        else json(res, { success: false }, 401);
        return;
      }
      account.cookie = `fixture-${account.id}-${++account.rotation}`;
      res.setHeader('Set-Cookie', [
        `SCMSESSID=${account.cookie}; Path=/; HttpOnly; SameSite=Lax`,
        `XSRF-TOKEN=fixture-xsrf-${account.id}-${account.rotation}; Path=/; SameSite=Lax`,
        'JSESSIONID=ignored; Path=/', 'XSRF-TOKEN=deleted; Path=/',
      ]);
      const p = url.searchParams;
      if (url.pathname.endsWith('/getMessageCount') || url.pathname.endsWith('/queryFulfilmentStatistic')) {
        account.health[backendName]++;
        if (account.mode === 'aic-html' && backendName === 'aic') {
          res.writeHead(200, { 'Content-Type': 'text/html' }).end('<!doctype html><title>Login</title>');
          return;
        }
        return json(res, { success: !(account.mode === 'aic-failure' && backendName === 'aic'), data: 0 });
      }
      if (url.pathname.endsWith('/queryWarehouseList')) {
        assert.equal(backendName, 'icp');
        assert.equal(p.get('type'), '1');
        return json(res, { success: true, data: [
          { warehouseCode: 'OMS-LAZADA-VN-W-1', warehouseName: 'HCM Warehouse', warehouseAlias: 'HCM Warehouse' + account.nameSuffix },
          { warehouseCode: 'TEST WH & 2', warehouseName: 'Second warehouse', warehouseAlias: '' },
        ] });
      }
      const trigger = triggers.indexOf(url.pathname);
      if (trigger >= 0) {
        assert.equal(account.active, 0, 'Reports in the same profile must run sequentially');
        assert.equal(backendName, trigger < 2 ? 'aic' : 'bms');
        const warehouse = account.id === 2 ? 'TEST WH & 2' : 'OMS-LAZADA-VN-W-1';
        const expected = [
          { total: 'true' }, { productStatus: '1' },
          { pageIndex: '1', pageSize: '40', storeCode: warehouse },
          { code: '246', 'realTimeInvQueryParam.pageIndex': '1', 'realTimeInvQueryParam.pageSize': '20', 'realTimeInvQueryParam.warehouseCode': warehouse },
          { code: '205', 'queryParam.pageIndex': '1', 'queryParam.pageSize': '20' },
        ][trigger];
        assert.deepEqual(Object.fromEntries(p), expected);
        const task = { id: ++taskId, key: keys[trigger], polls: 0, name: names[trigger] + taskId + '-' + account.id + '.xlsx' };
        account.tasks.push(task);
        account.triggers.push(task.key);
        account.active++;
        maxConcurrentProfiles = Math.max(maxConcurrentProfiles, [...accounts.values()].filter(account => account.active > 0).length);
        return json(res, { success: true, data: task.id });
      }
      const task = account.tasks.find(task => task.id === Number(p.get('taskId')));
      assert(task, 'A profile can poll and download only its own task');
      assert.equal(backendName, 'bms');
      if (url.pathname.endsWith('/getTaskById')) {
        task.polls++;
        if (account.mode === 'task-failure' && task.key === keys[1]) {
          account.active--;
          return json(res, { success: true, data: { taskId: task.id, status: 'FAILED' } });
        }
        const ready = task.polls >= 4 && account.mode !== 'pending';
        if (ready) account.active--;
        return json(res, { success: true, data: {
          taskId: task.id, status: ready ? 'SUCCESS' : 'PROCESSING',
          progress: [0, '62', 100, 100][Math.min(3, task.polls - 1)],
          exportFileName: ready ? task.name : '',
          exportFileUrl: '//untrusted.invalid/ignored-by-client',
        } });
      }
      assert(url.pathname.endsWith('/getDownloadFile'));
      assert(task.polls >= 4, 'Do not download at 100% until the status is SUCCESS');
      if (account.mode === 'task-failure' && task.key === keys[0]) return json(res, { success: false, message: 'not an XLSX' });
      account.downloads.push(task.name);
      res.writeHead(200, { 'Content-Type': 'application/vnd.ms-excel;charset=UTF-8', 'Content-Disposition': 'attachment;filename=' + task.name, 'Content-Length': workbook.length });
      res.end(workbook);
    } catch (error) {
      problems.push(error.message);
      json(res, { success: false }, 400);
    }
  };
}

const aic = await listen(backend('aic'));
const bms = await listen(backend('bms'));
const icp = await listen(backend('icp'));
const base = 20000 + Math.floor(Math.random() * 9500);
const profilePort = id => base + Number.parseInt(id.slice(0, 8), 16) % 10000 + 1;
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
let child;
let shell;

async function connect(port, match) {
  for (let attempt = 0; attempt < 150; attempt++) {
    try {
      const tabs = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json();
      const target = tabs.find(match);
      if (!target) { await delay(100); continue; }
      const socket = new WebSocket(target.webSocketDebuggerUrl);
      await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
      sockets.push(socket);
      let id = 0;
      const pending = new Map();
      socket.onmessage = event => {
        const message = JSON.parse(event.data);
        const waiter = pending.get(message.id);
        if (!waiter) return;
        pending.delete(message.id);
        if (message.error) waiter.reject(Error(message.error.message));
        else waiter.resolve(message.result);
      };
      socket.onclose = () => { for (const waiter of pending.values()) waiter.reject(Error('Debugger closed')); };
      return expression => new Promise((resolve, reject) => {
        const key = ++id;
        const timer = setTimeout(() => { pending.delete(key); reject(Error('Script timeout')); }, 8000);
        pending.set(key, {
          resolve: result => {
            clearTimeout(timer);
            if (result.exceptionDetails) reject(Error(result.exceptionDetails.exception?.description || 'Script error'));
            else resolve(result.result.value);
          },
          reject: error => { clearTimeout(timer); reject(error); },
        });
        socket.send(JSON.stringify({ id: key, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true, userGesture: true } }));
      });
    } catch { await delay(100); }
  }
  throw Error('Missing browser test target');
}

async function wait(expression, timeout = 20000, evaluate = shell) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (problems.length) throw Error(problems.join('\n'));
    if (await evaluate(expression)) return;
    await delay(100);
  }
  throw Error('Condition timeout: ' + expression);
}

const send = value => shell('send(' + JSON.stringify({ provider: 'lazada', ...value }) + ')');
const idle = () => wait('state.mass.profiles.filter(p=>p.provider==="lazada").every(p=>!p.running&&!p.queued)');
async function waitServer(predicate, timeout = 20000) {
  const deadline = Date.now() + timeout;
  while (!predicate()) {
    if (problems.length) throw Error(problems.join('\n'));
    if (Date.now() >= deadline) throw Error('Server condition timeout');
    await delay(50);
  }
}

try {
  child = spawn(path.join(root, 'target/debug/accountdeck.exe'), ['--data-dir', workspace], {
    windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, ACCOUNTDECK_QA_CDP_BASE: String(base), ACCOUNTDECK_QA_LAZADA_ORIGIN: origin,
      ACCOUNTDECK_QA_LAZADA_AIC: aic, ACCOUNTDECK_QA_LAZADA_BMS: bms, ACCOUNTDECK_QA_LAZADA_ICP: icp },
  });
  child.stderr.on('data', data => process.stderr.write(data));
  shell = await connect(base, tab => tab.title === 'AccountDeck');
  await wait('state.version === "0.6.2"');
  const profiles = [];
  const pages = [];
  for (const id of [1, 2, 3]) {
    await shell('send(' + JSON.stringify({ op: 'add', name: 'BMS ' + id, url: origin + '/sign-in/' + id }) + ')');
    await wait('state.mass.profiles.filter(p=>p.provider==="lazada").length===' + id);
    const profile = await shell('state.active');
    profiles.push(profile);
    const page = await connect(profilePort(profile), tab => tab.url.startsWith(origin));
    pages.push(page);
    await wait('location.origin===' + JSON.stringify(origin) + '&&document.readyState==="complete"', 20000, page);
    assert.equal(await page('document.cookie.includes("SCMSESSID")'), false);
  }
  await wait('state.mass.profiles.every(p=>p.signed_in===true)');
  checks.push('automatic-profile-detection-and-native-HttpOnly-cookie-capture');
  await shell('document.getElementById("massDownload").click()');
  assert.equal(await shell('document.getElementById("massProvider").value'), 'lazada');
  assert.equal(await shell('document.querySelectorAll("[data-report]").length'), 5);
  await shell('document.getElementById("massLookup").click()');
  await wait('document.querySelectorAll("#massWarehouseOptions option").length===2&&!state.mass.profiles.find(p=>p.name==="BMS 3").running&&!state.mass.profiles.find(p=>p.name==="BMS 3").queued');
  checks.push('dynamic-authenticated-warehouse-lookup');
  assert.equal(await shell('document.getElementById("massWarehouseName").textContent'), 'HCM Warehouse');
  const healthBeforeRefresh = { ...accounts.get(3).health };
  accounts.get(3).nameSuffix = ' refreshed';
  assert.equal(await shell('document.getElementById("massLookup").click();document.getElementById("massLookup").textContent'), 'Refreshing…');
  await wait('document.getElementById("massWarehouseName").textContent==="HCM Warehouse refreshed"&&!state.mass.profiles.find(p=>p.name==="BMS 3").running');
  assert(accounts.get(3).health.aic > healthBeforeRefresh.aic && accounts.get(3).health.bms > healthBeforeRefresh.bms);
  assert.equal(accounts.get(3).triggers.length, 0);
  await shell('document.getElementById("massWarehouseCode").value="TEST WH & 2";document.getElementById("massWarehouseCode").dispatchEvent(new Event("input"))');
  assert.equal(await shell('document.getElementById("massWarehouseName").textContent'), 'Second warehouse');
  await shell('document.getElementById("massWarehouseCode").value="OMS-LAZADA-VN-W-1";document.getElementById("massWarehouseCode").dispatchEvent(new Event("input"))');
  checks.push('refresh-status-verifies-both-backends-and-displays-current-warehouse-names-without-exporting');
  await send({ op: 'mass_save', id: profiles[1], config: { warehouse_code: 'TEST WH & 2', keepalive_minutes: 0 } });
  await idle();
  for (const [value, directory] of [['multichannal', allocationFolder], ['export', destination]]) {
    await shell('send(' + JSON.stringify({ op: 'download_rule_save', value, directory }) + ')');
  }
  await shell('send({op:"download_conditional",enabled:true})');
  await shell(`(() => {
    const picker = document.getElementById('massProfile');
    picker.value = ${JSON.stringify(profiles[0])};
    picker.dispatchEvent(new Event('change'));
  })()`);
  await shell(`(() => {
    const receive = window.receiveState;
    window.qaCompileLabels = new Set();
    window.receiveState = next => {
      receive(next);
      for (const value of document.querySelectorAll('#massTasks .mass-task span:last-child')) window.qaCompileLabels.add(value.textContent);
    };
    const group = document.querySelector('.mass-targets');
    group.open = true;
    for (const input of group.querySelectorAll('input[data-profile]')) {
      input.checked = ${JSON.stringify(profiles.slice(0, 2))}.includes(input.value);
      input.dispatchEvent(new Event('change'));
    }
  })()`);
  assert.equal(await shell('document.querySelector("#massProfilePicker summary").textContent'), '2 profiles selected');
  await shell(`(() => {
    const search = document.getElementById('massProfileSearch');
    search.value = 'BMS 1'; search.dispatchEvent(new Event('input'));
  })()`);
  assert.equal(await shell('document.querySelectorAll("#massProfilePicker input[data-profile]").length'), 1);
  assert.equal(await shell('document.querySelector("#massProfilePicker summary").textContent'), '2 profiles selected');
  await shell(`(() => {
    const search = document.getElementById('massProfileSearch');
    search.value = ''; search.dispatchEvent(new Event('input'));
    document.getElementById('massRunSelected').click();
  })()`);
  checks.push('multicheck-profile-dropdown-preserves-selected-profiles-across-searches');
  await wait('state.download_items.filter(item=>item.status==="complete").length===10', 45000);
  await idle();
  assert.deepEqual(accounts.get(1).triggers, keys);
  assert.deepEqual(accounts.get(2).triggers, keys);
  assert.deepEqual(accounts.get(3).triggers, []);
  checks.push('all-five-exact-endpoints-parameters-and-only-the-two-checked-profiles');
  for (const account of accounts.values()) {
    for (const name of account.downloads) {
      const folder = name.startsWith('multichannal') ? allocationFolder : destination;
      assert.deepEqual(await readFile(path.join(folder, name)), workbook);
    }
  }
  assert.equal((await readdir(destination)).length, 8);
  assert.equal((await readdir(allocationFolder)).length, 2);
  checks.push('authenticated-XLSX-binaries-original-filenames-and-first-match-folder-rules');
  assert.equal(loginRedirects, 0);
  for (const id of [1, 2]) assert(accounts.get(id).rotation > 25);
  assert(maxConcurrentProfiles >= 2, 'Selected profiles must actually compile reports concurrently');
  checks.push('concurrent-profiles-with-sequential-per-profile-reports-and-isolated-cookie-rotation');
  const labels = await shell('[...window.qaCompileLabels]');
  for (const percent of [0, 62, 100]) assert(labels.includes('Compiling · ' + percent + '%'));
  checks.push('progress-from-zero-through-100-waits-for-SUCCESS-before-download');

  await shell(`(() => {
    for (const input of document.querySelectorAll('[data-report]')) input.checked = ['01_fulfilment_sku','05_inventory_aging'].includes(input.dataset.report);
    document.getElementById('massRunSelected').click();
  })()`);
  await wait('state.download_items.filter(item=>item.status==="complete").length===14', 30000);
  await idle();
  for (const id of [1, 2]) assert.deepEqual(accounts.get(id).triggers.slice(5), [keys[0], keys[4]]);
  assert.equal(accounts.get(3).triggers.length, 0);
  checks.push('checkbox-report-subset-applies-to-every-selected-profile');

  accounts.get(2).mode = 'task-failure';
  await send({ op: 'mass_run', id: profiles[1], config: { reports: [keys[0], keys[1], keys[4]], warehouse_code: 'TEST WH & 2', keepalive_minutes: 0 } });
  await wait('state.download_items.filter(item=>item.status==="complete").length===15');
  await idle();
  assert((await shell('state.mass.profiles.find(p=>p.name==="BMS 2").status.message')).includes('2 failed'));
  const filenames = [...await readdir(destination), ...await readdir(allocationFolder)];
  assert.equal(filenames.length, 15);
  assert(!filenames.some(name => name.endsWith('.part')));
  checks.push('failed-task-and-JSON-binary-are-isolated-without-saving-an-error-file');
  accounts.get(2).mode = '';

  accounts.get(1).mode = 'redirect';
  await send({ op: 'mass_run', id: profiles[0], config: { reports: [keys[0]], interval_minutes: 1, keepalive_minutes: 1 } });
  await wait('state.mass.profiles.find(p=>p.name==="BMS 1").status.paused===true');
  assert.equal(loginRedirects, 0);
  assert.equal(accounts.get(1).unauthorized, 1);
  checks.push('auth-redirect-is-not-followed-and-pauses-the-account');
  accounts.get(1).mode = '401';
  await send({ op: 'mass_run', id: profiles[0] });
  await waitServer(() => accounts.get(1).unauthorized === 2);
  await wait('state.mass.profiles.find(p=>p.name==="BMS 1").status.paused===true&&!state.mass.profiles.find(p=>p.name==="BMS 1").running');
  assert.equal(accounts.get(1).unauthorized, 2);
  checks.push('HTTP-401-fails-once-without-retry');

  accounts.get(3).mode = 'aic-failure';
  await send({ op: 'mass_lookup', id: profiles[2] });
  await wait('state.mass.profiles.find(p=>p.name==="BMS 3").status.paused===true');
  assert.equal(accounts.get(3).triggers.length, 0);
  checks.push('both-backends-must-pass-health-validation');
  const aicChecks = accounts.get(3).health.aic;
  accounts.get(3).mode = 'aic-html';
  await send({ op: 'mass_lookup', id: profiles[2] });
  await waitServer(() => accounts.get(3).health.aic > aicChecks);
  await wait('state.mass.profiles.find(p=>p.name==="BMS 3").status.paused===true&&!state.mass.profiles.find(p=>p.name==="BMS 3").running');
  checks.push('HTML-login-response-also-pauses-the-session');
  accounts.get(3).mode = '';
  assert.equal(await shell('state.mass.profiles.find(p=>p.name==="BMS 3").signed_in'), false);
  assert.equal(await shell('state.mass.profiles.find(p=>p.name==="BMS 3").status.warehouses.length'), 0);
  accounts.get(3).nameSuffix = ' signed-in';
  await shell(`(() => {
    const picker = document.getElementById('massProfile');
    picker.value = ${JSON.stringify(profiles[2])};
    picker.dispatchEvent(new Event('change'));
    document.getElementById('massLookup').click();
  })()`);
  await wait('state.mass.profiles.find(p=>p.name==="BMS 3").signed_in===true&&state.mass.profiles.find(p=>p.name==="BMS 3").status.paused===false&&document.getElementById("massWarehouseName").textContent==="HCM Warehouse signed-in"&&!state.mass.profiles.find(p=>p.name==="BMS 3").running');
  assert.equal(accounts.get(3).triggers.length, 0);
  checks.push('refresh-status-recovers-sign-in-and-refills-names-after-session-expiry');

  const beforeKeepAlive = { ...accounts.get(2).health };
  await send({ op: 'mass_save', id: profiles[1], config: { reports: [keys[0]], warehouse_code: 'TEST WH & 2', interval_minutes: 0, keepalive_minutes: 1 } });
  await send({ op: 'mass_run', id: profiles[2], config: { reports: [keys[0]], interval_minutes: 1, keepalive_minutes: 0 } });
  await wait('state.download_items.filter(item=>item.status==="complete").length===16');
  await idle();
  await wait('state.download_items.filter(item=>item.status==="complete").length===17', 80000);
  await idle();
  assert(accounts.get(2).health.bms > beforeKeepAlive.bms && accounts.get(2).health.aic > beforeKeepAlive.aic);
  assert.equal(accounts.get(1).unauthorized, 2, 'Expired profiles must not retry on schedule');
  await send({ op: 'mass_save', id: profiles[1], config: { reports: [keys[0]], warehouse_code: 'TEST WH & 2', interval_minutes: 0, keepalive_minutes: 0 } });
  await send({ op: 'mass_save', id: profiles[2], config: { reports: [keys[0]], interval_minutes: 0, keepalive_minutes: 0 } });
  checks.push('real-minute-report-schedule-and-dual-backend-session-keepalive-with-expired-profile-paused');

  accounts.get(3).mode = 'pending';
  await send({ op: 'mass_run', id: profiles[2] });
  await wait('state.mass.profiles.find(p=>p.name==="BMS 3").status.tasks["01_fulfilment_sku"]?.startsWith("Compiling")');
  await send({ op: 'mass_stop', id: profiles[2] });
  await idle();
  assert.equal((await shell('state.download_items.filter(item=>item.status==="complete").length')), 17);
  for (const account of accounts.values()) account.active = 0;
  checks.push('stop-cancels-a-compiling-run-without-downloading');

  const persisted = await readFile(path.join(workspace, 'accounts.json'), 'utf8');
  assert(persisted.includes('lazada_download'));
  assert(persisted.includes('TEST WH & 2'));
  assert(!persisted.includes('SCMSESSID') && !persisted.includes('fixture-xsrf') && !persisted.includes('fixture-1-'));
  assert.deepEqual(problems, []);
  checks.push('report-settings-persist-without-cookie-or-session-values');
  const summary = { passed: true, checks, output };
  await writeFile(path.join(output, 'summary.json'), JSON.stringify(summary, null, 2));
  console.log(JSON.stringify(summary));
} catch (error) {
  if (shell) {
    try { await writeFile(path.join(output, 'failure-state.json'), JSON.stringify(await shell('state'), null, 2)); } catch {}
  }
  throw error;
} finally {
  for (const socket of sockets) socket.close();
  if (child && child.exitCode === null) { child.kill(); await once(child, 'exit'); }
  for (const server of servers) { server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); }
}

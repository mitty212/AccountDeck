async function anchanto(settings, send, session, signal) {
  const origin = settings.origin;
  if (location.origin !== origin) {
    send({ kind: 'end', error: 'tab_session' });
    return;
  }

  const inventory = 'inventory_product_activities';
  const orders = 'order_activities';
  const step = settings.test ? 30 : 1800;
  const poll = settings.test ? 55 : 9000;
  const apiMedia = 'application/vnd.api+json';
  if (!session) {
    send({ kind: 'end', error: 'tab_session' });
    return;
  }
  const { account, token } = session;
  const headers = {
    'api-token': token,
    'x-language': 'en',
    'cache-control': 'no-cache',
    pragma: 'no-cache',
  };
  if ((account.is_master_account === true || account.is_multy_seller_user === true) &&
      typeof account.seller_code === 'string' && /^[!-~]{1,128}$/.test(account.seller_code)) {
    headers['seller-code'] = account.seller_code;
  }

  let savedJobs = 0;
  let skipped = 0;
  let failed = 0;
  const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
  const abort = (code) => Object.assign(new Error(code), { code });
  async function api(path, pairs, { table = false, trigger = false } = {}) {
    const url = new URL(settings.api + path);
    url.search = new URLSearchParams(pairs);
    const media = table ? apiMedia : 'application/json';
    for (let attempt = 0; ; attempt++) {
      if (signal.aborted) throw abort('stopped');
      let response;
      try {
        response = await fetch(url, {
          credentials: 'include',
          cache: 'no-store',
          redirect: 'error',
          referrer: origin + '/',
          referrerPolicy: 'origin',
          signal: AbortSignal.any([signal, AbortSignal.timeout(30000)]),
          headers: { ...headers, accept: media, 'content-type': media },
        });
      } catch {
        if (!trigger && attempt < 2) { await sleep(step); continue; }
        throw abort('connection');
      }
      if (response.status === 401) throw abort('unauthorized');
      if (response.status >= 500 && !trigger && attempt < 2) { await sleep(step); continue; }
      if (!response.ok) throw abort(response.status === 403 ? 'permission' : 'response');
      let value;
      try { value = await response.json(); }
      catch { throw abort('response'); }
      if (Number(value?.status_code) === 1100) throw abort('unauthorized');
      if (![1000, 1200].includes(Number(value?.status_code))) throw abort('response');
      return value;
    }
  }

  const indexed = (field, ids) => ids.map((value, i) => [`filter[${field}][${i}]`, value]);
  const csv = (field, ids) => [`filter[${field}]`, ids.join(',')];
  const id = row => Number(row.id);
  const rows = body => Array.isArray(body.data) ? body.data : [];
  const list = (queue, size) => api('/bulk_activities', [
    ['filter[activity_type]', queue], ['page[size]', size]
  ], { table: true }).then(rows);

  try {
    if (settings.kind === 'lookup') {
      const stores = await api('/seller_marketplaces', [['filter[type]', 'all_stores'], ['include', 'marketplace']]);
      const warehouses = await api('/warehouses', [['all_warehouses', 'true']]);
      const options = body => rows(body).slice(0, 3000).flatMap(row =>
        Number.isSafeInteger(id(row)) && id(row) > 0 && typeof row.attributes?.name === 'string'
          ? [{ id: id(row), name: row.attributes.name.slice(0, 160) }] : []);
      send({ kind: 'options', stores: options(stores), warehouses: options(warehouses) });
      send({ kind: 'end' });
      return;
    }

    const { stores, warehouses, days_back: days, reports } = settings.config;
    const date = new Intl.DateTimeFormat('en-CA', {
      timeZone: 'Asia/Ho_Chi_Minh', year: 'numeric', month: '2-digit', day: '2-digit'
    });
    const compact = value => ['year', 'month', 'day'].map(type =>
      date.formatToParts(value).find(part => part.type === type).value).join('');
    const now = Date.now();
    const range = [compact(now - days * 86400000), compact(now)].join(',');
    const orderDate = ['filter[order_date]', range];
    const storeIndex = indexed('seller_marketplace_id', stores);
    const warehouseIndex = indexed('warehouse_id', warehouses);
    const storeCsv = csv('seller_marketplace_id', stores);
    const warehouseCsv = csv('warehouse_id', warehouses);
    const booleanFilters = [['filter[flash_promo]', 'false'], ['filter[is_hero_sku]', 'false']];
    const inbound = state => ({
      report: 'incoming', key: state, queue: inventory, action: 'Inbound Consignment Report',
      check: ['/consignments', [...booleanFilters, ...warehouseIndex,
        ['filter[state]', state], ['page[size]', 1], ['include', 'seller_marketplace']]],
      export: ['/reports/download_inbound_consignments_export', [
        ['consignment_ids', 'all'], ['state', state], ...booleanFilters, warehouseCsv, ['filter[state]', state]
      ]],
    });
    const tasks = [
      { report: 'wsl', key: 'wsl', queue: inventory, action: 'WSL export',
        export: ['/inventory_products/get_wsl_data', warehouseIndex] },
      { report: 'new_orders', key: 'new_orders', queue: orders, action: 'New Order Export',
        check: ['/orders/pending_orders_summary', [...storeIndex, orderDate, ...booleanFilters, ['page[size]', 1]]],
        export: ['/reports/download_orders_report', [['order_ids', 'all'], ['state', 'new'], storeCsv, orderDate]] },
      { report: 'unsynced', key: 'unsynced', queue: orders, action: 'Unsync Order Export',
        check: ['/orders/unsynced_orders', [...storeIndex, ['page[size]', 1], ['include', 'seller_marketplace,line_item_details']]],
        export: ['/reports/download_unsync_orders_report', [['order_ids', 'all'], storeCsv]] },
      inbound('approve'),
      inbound('in_transit'),
    ].filter(task => reports.includes(task.report));
    const taskStatuses = new Map();
    const update = (task, status) => {
      if (taskStatuses.get(task.key) === status) return;
      taskStatuses.set(task.key, status);
      send({ kind: 'task', key: task.key, status });
    };
    const baselines = new Map();
    for (const queue of new Set(tasks.map(task => task.queue))) {
      const previous = await list(queue, 10);
      baselines.set(queue, Math.max(0, ...previous.map(row => id(row) || 0)));
    }
    const claimed = new Set();
    const active = new Map();
    let inboundUnclaimed = false;

    function updateExport(task, row) {
      const a = row.attributes || {};
      if (a.status === 'Failed') {
        failed++;
        update(task, 'Failed');
        return true;
      }
      if (a.status !== 'Completed' || typeof a.download_url !== 'string' || !a.download_url.trim()) {
        const value = a.progress_status?.percentage;
        const percent = typeof value === 'number' || (typeof value === 'string' && value.trim())
          ? Number(value)
          : NaN;
        const available = Number.isFinite(percent) && percent >= 0 && percent <= 100;
        update(task, available ? 'Compiling · ' + Math.floor(percent) + '%' : 'Compiling');
        return false;
      }
      update(task, 'Saving');
      send({ kind: 'file', key: task.key, url: a.download_url.trim(),
        name: typeof a.file_name === 'string' ? a.file_name.trim() : '' });
      savedJobs++;
      return true;
    }

    for (const task of tasks) {
      if (task.key === 'in_transit' && inboundUnclaimed) {
        failed++;
        update(task, 'Blocked by unclaimed inbound job');
        continue;
      }
      let exportAttempted = false;
      try {
        update(task, 'Checking');
        if (task.check) {
          const body = await api(...task.check, { table: true });
          const empty = Number(body.status_code) === 1200 || !rows(body).length ||
            (task.report === 'incoming' ? Number(body.meta?.total_count) === 0 :
              !(Number(body.meta?.total_count) > 0));
          if (empty) {
            skipped++;
            update(task, 'Skipped · no records');
            continue;
          }
        }
        exportAttempted = true;
        const triggered = await api(...task.export, { trigger: true });
        if (Number(triggered.status_code) !== 1000) throw abort('response');
        update(task, 'Finding export');
        let match;
        for (let i = 0; i < 15 && !match; i++) {
          if (i) await sleep(step);
          const candidates = (await list(task.queue, 15)).filter(row =>
            id(row) > baselines.get(task.queue) && !claimed.has(String(row.id)) &&
            row.attributes?.action_name === task.action &&
            (account.id == null || String(row.attributes.user_id) === String(account.id)));
          if (candidates.length > 1) throw abort('ambiguous');
          match = candidates[0];
        }
        if (!match) throw abort('unclaimed');
        const key = String(match.id);
        claimed.add(key);
        if (!updateExport(task, match)) active.set(key, task);
      } catch (error) {
        if (['unauthorized', 'stopped'].includes(error.code)) throw error;
        if (task.key === 'approve' && exportAttempted) inboundUnclaimed = true;
        failed++;
        update(task, {
          ambiguous: 'More than one matching export', unclaimed: 'Export did not appear',
          permission: 'Access denied', connection: 'Request timed out', response: 'Report request failed'
        }[error.code] || 'Report request failed');
      }
    }

    const stop = Date.now() + (settings.test ? 3000 : 35 * 60000);
    while (active.size && Date.now() < stop) {
      await sleep(poll);
      for (const queue of new Set([...active.values()].map(task => task.queue))) {
        const latest = await list(queue, 25);
        for (const row of latest) {
          const key = String(row.id);
          const task = active.get(key);
          if (task?.queue === queue && updateExport(task, row)) active.delete(key);
        }
      }
    }
    for (const task of active.values()) {
      failed++;
      update(task, 'Timed out waiting for export');
    }
    send({ kind: 'end', ready: savedJobs, skipped, failed });
  } catch (error) {
    send({ kind: 'end', error: ['tab_session', 'unauthorized', 'permission', 'connection', 'response', 'stopped'].includes(error.code)
      ? error.code : 'response' });
  }
}

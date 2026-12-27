'use strict';

(() => {
  const reportNames = {
    new_orders: 'New Orders',
    unsynced: 'Unsynced Orders',
    incoming: 'Incoming Stocks',
    approve: 'Incoming Stocks · In-Process',
    in_transit: 'Incoming Stocks · In-Transit',
    wsl: 'WSL',
    '01_fulfilment_sku': 'Quản lý SKU xử lý · Fulfilment SKU',
    '02_platform_product': 'Manage Platform Product · Online',
    '03_multi_stock_allocation': 'Manage Multi Stock Allocation',
    '04_realtime_inventory': 'Tồn kho thực tế · Export All',
    '05_inventory_aging': 'Báo cáo thời gian lưu kho · SKU - Venture',
  };
  const launch = $('massDownload');
  let panel = null;

  function profiles() {
    return state.mass?.profiles || [];
  }

  function refresh() {
    const accounts = profiles();
    launch.classList.toggle('hidden', !accounts.length);
    if (modalKind !== 'mass' || !panel?.node.isConnected) return;
    const selected = accounts.find(account => account.id === panel.id && account.provider === panel.provider);
    if (!selected) {
      showPanel();
      return;
    }
    panel.refresh(selected, accounts);
  }

  function storePicker(saved) {
    const selected = new Set(saved);
    const group = el('fieldset', 'mass-store-picker');
    group.append(el('legend', 'field', 'Stores'));
    const search = field('Search stores', '', false, 'search');
    search.input.id = 'massStoreSearch';
    search.input.placeholder = 'Name or store ID';
    search.input.autocomplete = 'off';
    const list = el('div', 'mass-store-list');
    list.id = 'mass_stores';
    const count = el('span', 'small muted');
    count.setAttribute('role', 'status');
    group.append(search.wrap, list, count);
    let known = null;
    let stores = [];

    const searchable = value => value.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
    function updateCount() {
      count.textContent = selected.size + ' selected';
    }

    function render() {
      const query = searchable(search.input.value.trim());
      const matches = stores.filter(store => searchable(store.name).includes(query) ||
        String(store.id).includes(query));
      list.replaceChildren(...matches.map(store => {
        const choice = check(store.name, '', selected.has(store.id));
        choice.input.value = String(store.id);
        choice.input.onchange = () => {
          if (choice.input.checked) selected.add(store.id);
          else selected.delete(store.id);
          updateCount();
        };
        return choice.wrap;
      }));
      if (!matches.length) {
        list.append(el('p', 'small muted', query ? 'No matching stores.' : 'Load stores to see the list.'));
      }
      updateCount();
    }

    search.input.oninput = render;
    return {
      group,
      selected: () => [...selected],
      refresh(options) {
        const signature = JSON.stringify(options);
        if (known === signature) return;
        known = signature;
        const names = new Map(options.map(store => [store.id, store.name]));
        for (const id of selected) {
          if (!names.has(id)) names.set(id, '#' + id);
        }
        stores = [...names].map(([id, name]) => ({ id, name }));
        render();
      },
    };
  }

  function showPanel() {
    const available = profiles();
    if (!available.length) return;
    const existing = modalKind === 'mass' ? panel?.id : state.active;
    const provider = modalKind === 'mass' ? panel?.provider : null;
    const first = available.find(account => account.id === existing && (!provider || account.provider === provider)) || available[0];
    const accounts = available.filter(account => account.provider === first.provider);
    const lazada = first.provider === 'lazada';
    const modal = openModal('mass', 'Mass Download', lazada ? 'Lazada BMS reports' : 'Anchanto OMS reports');
    const siteLabel = el('label', 'field', 'Website');
    const site = el('select');
    site.id = 'massProvider';
    for (const [key, name] of [['anchanto', 'Anchanto OMS'], ['lazada', 'Lazada BMS']]) {
      if (!available.some(account => account.provider === key)) continue;
      const option = el('option', '', name);
      option.value = key;
      site.append(option);
    }
    site.value = first.provider;
    siteLabel.append(site);
    modal.append(siteLabel);
    const profile = field('Report profile', '', true);
    profile.input.remove();
    const picker = el('select');
    picker.id = 'massProfile';
    picker.setAttribute('aria-label', 'Report profile');
    for (const account of accounts) {
      const item = el('option', '', account.name);
      item.value = account.id;
      picker.append(item);
    }
    profile.wrap.append(picker);
    picker.value = first.id;
    modal.append(profile.wrap);

    const connection = el('div', 'notice mass-notice');
    connection.setAttribute('role', 'status');
    modal.append(connection);
    const current = el('div');
    current.id = 'massTasks';
    modal.append(current);

    const form = el('div', 'mass-form');
    const options = el('div', 'fields mass-options');
    const selectedReports = [];
    const keys = lazada ? ['01_fulfilment_sku', '02_platform_product', '03_multi_stock_allocation',
      '04_realtime_inventory', '05_inventory_aging'] : ['new_orders', 'unsynced', 'incoming', 'wsl'];
    for (const key of keys) {
      const choice = check(reportNames[key], key === 'unsynced'
        ? 'Anchanto may include unsynced orders from other stores.' : '', first.config.reports.includes(key));
      choice.input.dataset.report = key;
      options.append(choice.wrap);
      selectedReports.push([key, choice.input]);
    }
    form.append(options);

    const filters = el('div', 'fields mass-options');
    const stores = storePicker(first.config.stores || []);
    const warehouseLabel = el('label', 'field', 'Warehouses');
    const warehouses = el('select');
    warehouses.multiple = true;
    warehouses.id = 'mass_warehouses';
    warehouseLabel.append(warehouses);
    const warehouseCode = field('Warehouse code', first.config.warehouse_code || 'OMS-LAZADA-VN-W-1');
    warehouseCode.input.id = 'massWarehouseCode';
    warehouseCode.input.maxLength = 160;
    const warehouseOptions = el('datalist');
    warehouseOptions.id = 'massWarehouseOptions';
    warehouseCode.input.setAttribute('list', warehouseOptions.id);
    warehouseCode.wrap.append(warehouseOptions);
    if (lazada) filters.append(warehouseCode.wrap);
    else filters.append(stores.group, warehouseLabel);
    form.append(filters);
    const lookup = button(lazada ? 'Load warehouses' : 'Load stores and warehouses', 'secondary', () => send({ op: 'mass_lookup', id: first.id, provider: first.provider }));
    lookup.id = 'massLookup';
    form.append(lookup);

    const timing = el('div', 'fields');
    const days = field('New Orders · days back', first.config.days_back, false, 'number');
    days.input.min = '0';
    days.input.max = '365';
    days.input.id = 'massDays';
    const interval = field('Interval in minutes · 0 turns it off', first.config.interval_minutes, false, 'number');
    interval.input.min = '0';
    interval.input.max = '10080';
    interval.input.id = 'massInterval';
    const keepalive = field('Session check interval in minutes · 0 turns it off', first.config.keepalive_minutes ?? 15, false, 'number');
    keepalive.input.id = 'massKeepAlive';
    keepalive.input.min = '0';
    keepalive.input.max = '1440';
    if (lazada) timing.append(interval.wrap, keepalive.wrap);
    else timing.append(days.wrap, interval.wrap);
    form.append(timing, el('p', 'small muted', 'Intervals run while AccountDeck is open and unlocked. Each profile waits for its current run to finish. Files follow Download settings. An unmatched file opens Save As when filename rules are enabled.'));
    modal.append(form);

    const reportSelection = () => selectedReports.filter(([, input]) => input.checked).map(([key]) => key);
    const config = () => lazada ? ({
      warehouse_code: warehouseCode.input.value.trim(),
      keepalive_minutes: Number(keepalive.input.value),
      interval_minutes: Number(interval.input.value),
      reports: reportSelection(),
    }) : ({
      stores: stores.selected(),
      warehouses: [...warehouses.selectedOptions].map(o => Number(o.value)),
      days_back: Number(days.input.value),
      interval_minutes: Number(interval.input.value),
      reports: reportSelection(),
    });
    function command(op) {
      if (!interval.input.reportValidity() || (lazada ? !keepalive.input.reportValidity() : !days.input.reportValidity())) return;
      if (!reportSelection().length) { showError('Select at least one report.'); return; }
      send({ op, id: first.id, provider: first.provider, config: config() });
    }
    const controls = el('div', 'mass-actions');
    const save = button('Save settings', 'secondary', () => command('mass_save'));
    const run = button('Run now', 'primary', () => command('mass_run'));
    run.id = 'massRun';
    const stop = button('Stop current run', 'secondary', () => send({ op: 'mass_stop', id: first.id, provider: first.provider }));
    stop.id = 'massStop';
    controls.append(save, run, stop);
    modal.append(controls);

    const group = el('details', 'mass-targets');
    group.append(el('summary', '', 'Run across profiles'));
    group.append(el('p', 'small muted', lazada
      ? 'Download the checked reports for every selected profile. Each uses its own sign-in and saved warehouse. Save warehouse changes before running across profiles.'
      : 'Each selected profile uses its saved report settings and its own sign-in.'));
    const selection = el('div');
    const runSelected = button('Run selected profiles', 'secondary', () => {
      const ids = [...selection.querySelectorAll('input:checked:not(:disabled)')].map(input => input.value);
      if (!ids.length) { showError('Select at least one profile.'); return; }
      if (!reportSelection().length) { showError('Select at least one report.'); return; }
      send({ op: 'mass_run_selected', ids, provider: first.provider, ...(lazada ? { reports: reportSelection() } : {}) });
    });
    runSelected.id = 'massRunSelected';
    group.append(selection, runSelected);
    modal.append(group);

    let knownWarehouses = null;
    function refreshWarehouses(options) {
      const signature = JSON.stringify(options);
      if (signature === knownWarehouses) return;
      if (lazada) {
        knownWarehouses = signature;
        warehouseOptions.replaceChildren(...options.map(item => {
          const option = el('option', '', item.name);
          option.value = item.code;
          return option;
        }));
        return;
      }
      const selected = knownWarehouses === null ? first.config.warehouses :
        [...warehouses.selectedOptions].map(option => Number(option.value));
      knownWarehouses = signature;
      const names = new Map(options.map(item => [item.id, item.name]));
      for (const id of selected) if (!names.has(id)) names.set(id, '#' + id);
      warehouses.replaceChildren(...[...names].map(([id, name]) => {
        const option = el('option', '', name);
        option.value = String(id);
        option.selected = selected.includes(id);
        return option;
      }));
    }
    panel = {
      node: form,
      id: first.id,
      provider: first.provider,
      refresh(account, all) {
        all = all.filter(item => item.provider === first.provider);
        const busy = account.running || account.queued;
        const siteName = lazada ? 'Lazada BMS' : 'Anchanto OMS';
        const session = account.signed_in === true ? (lazada ? 'Lazada BMS session cookie detected' : 'OMS sign-in detected') :
          account.signed_in === false ? 'Open the profile and sign in to ' + siteName :
          'Open the profile to check ' + siteName + ' sign-in';
        connection.textContent = account.status?.message || session;
        current.replaceChildren(...Object.entries(account.status?.tasks || {}).map(([key, value]) => {
          const row = el('div', 'mass-task');
          row.append(el('span', '', reportNames[key] || key), el('span', 'muted', value));
          return row;
        }));
        stores.refresh(account.status?.stores || []);
        refreshWarehouses(account.status?.warehouses || []);
        run.disabled = busy || account.sleeping;
        lookup.disabled = busy || account.sleeping;
        save.disabled = busy;
        stop.classList.toggle('hidden', !busy);
        const checked = new Set([...selection.querySelectorAll('input:checked')].map(input => input.value));
        selection.replaceChildren(...all.map(item => {
          const option = check(item.name, '', checked.has(item.id));
          option.input.value = item.id;
          option.input.disabled = item.running || item.queued || item.sleeping;
          return option.wrap;
        }));
      }
    };
    picker.onchange = () => {
      panel.id = picker.value;
      showPanel();
    };
    site.onchange = () => {
      panel.id = available.find(account => account.provider === site.value).id;
      panel.provider = site.value;
      showPanel();
    };
    refresh();
  }

  launch.onclick = showPanel;
  window.updateMassDownload = refresh;
  refresh();
})();

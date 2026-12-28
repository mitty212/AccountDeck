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
  const profileSelections = new Map();
  const searchable = value => value.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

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

  function profilePicker(accounts, provider, initial, onchange) {
    if (!profileSelections.has(provider)) profileSelections.set(provider, new Set([initial]));
    const selected = profileSelections.get(provider);
    const group = el('details', 'mass-targets mass-profile-picker');
    group.id = 'massProfilePicker';
    const summary = el('summary');
    const content = el('div', 'mass-profile-content');
    const search = field('Search profiles', '', false, 'search');
    search.input.id = 'massProfileSearch';
    search.input.autocomplete = 'off';
    const list = el('div', 'mass-profile-list');
    const actions = el('div', 'mass-actions');
    let current = accounts;
    let signature = '';

    function update() {
      const chosen = current.filter(account => selected.has(account.id));
      summary.textContent = chosen.length ? chosen.length + (chosen.length === 1 ? ' profile selected' : ' profiles selected') : 'Choose download profiles';
      onchange();
    }

    function matches() {
      const query = searchable(search.input.value.trim());
      return current.filter(account => searchable(account.name).includes(query));
    }

    function render() {
      list.replaceChildren(...matches().map(account => {
        const status = account.sleeping ? 'Asleep' : account.running ? 'Running' : account.queued ? 'Queued' : '';
        const choice = check(account.name, status, selected.has(account.id));
        choice.input.value = account.id;
        choice.input.dataset.profile = account.id;
        choice.input.disabled = account.sleeping;
        choice.input.onchange = () => {
          if (choice.input.checked) selected.add(account.id);
          else selected.delete(account.id);
          update();
        };
        return choice.wrap;
      }));
      if (!list.childElementCount) list.append(el('p', 'small muted', 'No matching profiles.'));
      update();
    }

    actions.append(button('Select all', 'secondary', () => {
      for (const account of matches()) if (!account.sleeping) selected.add(account.id);
      render();
    }), button('Clear', 'secondary', () => { selected.clear(); render(); }));
    search.input.oninput = render;
    content.append(search.wrap, actions, list);
    group.append(summary, content);
    return {
      group,
      selected: () => current.filter(account => selected.has(account.id) && !account.sleeping && !account.running && !account.queued).map(account => account.id),
      refresh(all) {
        current = all;
        for (const id of selected) if (!all.some(account => account.id === id)) selected.delete(id);
        const next = JSON.stringify(all.map(account => [account.id, account.name, account.running, account.queued, account.sleeping]));
        if (signature !== next) { signature = next; render(); }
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
    let runSelected;
    const targets = profilePicker(accounts, first.provider, first.id, () => {
      if (runSelected) runSelected.disabled = !targets.selected().length;
    });
    const targetLabel = el('div', 'field', 'Download profiles');
    targetLabel.append(targets.group);
    modal.append(targetLabel);
    const profile = field('Settings and progress for', '', true);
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
    const lookup = button('Refresh status', 'secondary', () => {
      lookup.disabled = true;
      lookup.textContent = 'Refreshing…';
      send({ op: 'mass_lookup', id: first.id, provider: first.provider });
    });
    lookup.id = 'massLookup';
    lookup.title = lazada ? 'Recheck BMS and AIC sign-in and reload warehouse names' : 'Recheck OMS sign-in and reload store and warehouse names';
    const statusControls = el('div', 'mass-status-controls');
    statusControls.append(connection, lookup);
    modal.append(statusControls);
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
    const warehouseName = el('span', 'small muted');
    warehouseName.id = 'massWarehouseName';
    warehouseName.setAttribute('role', 'status');
    warehouseCode.wrap.append(warehouseOptions, warehouseName);
    let availableWarehouses = [];
    function updateWarehouseName() {
      const code = warehouseCode.input.value.trim();
      warehouseName.textContent = availableWarehouses.find(item => item.code === code)?.name || '';
    }
    warehouseCode.input.oninput = updateWarehouseName;
    if (lazada) filters.append(warehouseCode.wrap);
    else filters.append(stores.group, warehouseLabel);
    form.append(filters);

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
    function valid() {
      return interval.input.reportValidity() && (lazada ? keepalive.input.reportValidity() : days.input.reportValidity());
    }
    function command(op) {
      if (!valid()) return;
      if (!reportSelection().length) { showError('Select at least one report.'); return; }
      send({ op, id: first.id, provider: first.provider, config: config() });
    }
    const controls = el('div', 'mass-actions');
    const save = button('Save settings', 'secondary', () => command('mass_save'));
    const run = button('Run this profile', 'secondary', () => command('mass_run'));
    run.id = 'massRun';
    const stop = button('Stop current run', 'secondary', () => send({ op: 'mass_stop', id: first.id, provider: first.provider }));
    stop.id = 'massStop';
    runSelected = button('Download selected profiles', 'primary', () => {
      const ids = targets.selected();
      if (!ids.length) { showError('Select at least one profile.'); return; }
      if (!reportSelection().length) { showError('Select at least one report.'); return; }
      if (ids.includes(first.id) && !valid()) return;
      send({ op: 'mass_run_selected', ids, provider: first.provider, reports: reportSelection(),
        ...(ids.includes(first.id) ? { id: first.id, config: config() } : {}) });
    });
    runSelected.id = 'massRunSelected';
    controls.append(runSelected, run, save, stop);
    modal.append(controls, el('p', 'small muted', 'Up to three profiles run concurrently using their own sign-ins and saved filters. The checked reports apply to all selected profiles.'));

    let knownWarehouses = null;
    function refreshWarehouses(options) {
      const signature = JSON.stringify(options);
      if (signature === knownWarehouses) return;
      if (lazada) {
        knownWarehouses = signature;
        availableWarehouses = options;
        warehouseOptions.replaceChildren(...options.map(item => {
          const option = el('option', '', item.name);
          option.value = item.code;
          option.label = item.name;
          return option;
        }));
        updateWarehouseName();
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
        lookup.textContent = account.refreshing ? 'Refreshing…' : 'Refresh status';
        save.disabled = busy;
        stop.classList.toggle('hidden', !busy);
        targets.refresh(all);
        runSelected.disabled = !targets.selected().length;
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

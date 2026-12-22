function readAnchantoSession() {
  function read(storage) {
    try {
      return JSON.parse(storage.getItem('userData') || '{}') || {};
    } catch {
      return {};
    }
  }
  const accounts = [read(localStorage), read(sessionStorage)];
  for (const key of ['clientToken', 'api_key']) {
    for (const account of accounts) {
      const token = account[key];
      if (typeof token === 'string' && /^[!-~]{1,512}$/.test(token)) {
        return { account, token };
      }
    }
  }
  return null;
}

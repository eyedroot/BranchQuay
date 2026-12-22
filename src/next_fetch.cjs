// Undici sends server-side fetches without a browser Origin. Mark only this local proxy.
const { channel } = require('node:diagnostics_channel');
const origin = process.env.BRANCHQUAY_SITE_URL;
const id = process.env.BRANCHQUAY_SITE_ID;
channel('undici:request:create').subscribe(({ request }) => {
  try {
    if (!origin || !id) return;
    const local = new URL(origin);
    const url = new URL(request.origin);
    if (url.protocol === local.protocol && url.port === local.port &&
        url.hostname.endsWith('.localhost') && typeof request.addHeader === 'function') {
      request.addHeader('x-branchquay-source', id);
    }
  } catch {
    // Diagnostics must not interrupt requests made by other Undici versions.
  }
});

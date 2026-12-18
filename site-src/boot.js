// Load the WebAssembly app, and register the offline cache. No other script runs on this page.
import init from './pkg/nanny_web.js';
init();
if ('serviceWorker' in navigator) navigator.serviceWorker.register('sw.js');

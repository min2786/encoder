'use strict';
const { contextBridge, ipcRenderer, webUtils } = require('electron');
const call = (ch) => (...a) => ipcRenderer.invoke(ch, ...a);
contextBridge.exposeInMainWorld('sid', {
  init: call('init'), setSetting: call('settings:set'),
  pickFiles: call('files:pick'), pickDir: call('dir:pick'),
  addFiles: (files) => ipcRenderer.invoke('files:add', [...files].map((f) => webUtils.getPathForFile(f)).filter(Boolean)),
  removeFile: call('files:remove'), estimate: call('estimate'),
  start: call('encode:start'), cancel: call('encode:cancel'),
  openOut: call('out:open'), drag: (i) => ipcRenderer.send('out:drag', i), kakao: call('kakao:send'), saveLog: call('log:save'),
  checkUpdate: call('update:check'), installUpdate: call('update:install'), restart: call('update:restart'),
  on: (ch, fn) => { if (['encode', 'update', 'added'].includes(ch)) ipcRenderer.on(ch, (_e, d) => fn(d)); },
});

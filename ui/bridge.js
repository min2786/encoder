'use strict';
// 화면(app.js)과 프로그램(Rust) 사이의 연결
const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
window.sid = {
  init: () => invoke('init'), setSetting: (key, value) => invoke('set_setting', { key, value }),
  pickFiles: () => invoke('pick_files'), pickDir: () => invoke('pick_dir'), addFiles: (paths) => invoke('add_files', { paths }),
  removeFile: (id) => invoke('remove_file', { id }), estimate: (ids) => invoke('estimate', { ids }),
  start: (o) => invoke('start', o), cancel: () => invoke('cancel'),
  openOut: () => invoke('open_out'), drag: (index) => invoke('drag_out', { index }), kakaoRooms: () => invoke('kakao_rooms'), kakaoOpen: () => invoke('kakao_open'), kakaoSend: (r) => invoke('kakao_send', r), saveLog: (name, text) => invoke('save_log', { name, text }),
  checkUpdate: () => invoke('check_update'), installUpdate: () => invoke('install_update'), restart: () => invoke('restart'),
  on: (ch, fn) => listen(ch, (e) => fn(e.payload)),
};

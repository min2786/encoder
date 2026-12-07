'use strict';
// 화면(app.js)과 프로그램(Rust) 사이의 연결
const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
window.sid = {
  init: () => invoke('init'), setSetting: (key, value) => invoke('set_setting', { key, value }),
  pickFiles: () => invoke('pick_files'), pickFolder: () => invoke('pick_folder'), pickDir: () => invoke('pick_dir'), pickAudio: () => invoke('pick_audio'), pickMark: () => invoke('pick_mark'), markImage: () => invoke('mark_image'),
  addFiles: (paths) => invoke('add_files', { paths }), removeFile: (id) => invoke('remove_file', { id }), estimate: (ids) => invoke('estimate', { ids }),
  start: (ids) => invoke('start', { ids }), cancel: () => invoke('cancel'),
  history: () => invoke('history'), openOut: (id) => invoke('open_out', { id }), drag: (id) => invoke('drag_out', { id }), saveLog: (name, text) => invoke('save_log', { name, text }),
  kakaoRooms: () => invoke('kakao_rooms'), kakaoOpen: () => invoke('kakao_open'), kakaoSend: (r) => invoke('kakao_send', r),
  checkUpdate: () => invoke('check_update'), installUpdate: () => invoke('install_update'), restart: () => invoke('restart'),
  win: (what) => window.__TAURI__.window.getCurrentWindow()[what](),
  on: (ch, fn) => listen(ch, (e) => fn(e.payload)),
};

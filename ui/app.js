const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const gb = (n) => n >= 1e12 ? (n / 1e12).toLocaleString("vi", { maximumFractionDigits: 1 }) + " TB" : n >= 1e9 ? (n / 1e9).toLocaleString("vi", { maximumFractionDigits: 1 }) + " GB"
  : n >= 1e6 ? Math.round(n / 1e6).toLocaleString("vi") + " MB" : Math.ceil(n / 1e3).toLocaleString("vi") + " KB";
const vm = (m) => m.slice(5) + "/" + m.slice(0, 4);
const KEYS = ["local", "both", "remote"];

let st = null, tab = "backup", off = new Set(), picked = new Set(), busy = false, needCode = false;

const accounts = () => Object.keys(st.overview.accounts).filter((a) => !off.has(a));

function cutoff() {
  const keep = +$("keep").value, d = new Date();
  // "Cũ hơn N tháng" chỉ lấy những tháng đã trọn vẹn qua mốc đó.
  d.setDate(1); d.setMonth(d.getMonth() - keep - 1);
  return d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0");
}

function months() {
  const out = {};
  for (const a of accounts())
    for (const [m, s] of Object.entries(st.overview.accounts[a])) {
      out[m] ??= { local: 0, both: 0, remote: 0 };
      for (const k of KEYS) out[m][k] += s[k];
    }
  const keys = Object.keys(out).sort();
  if (!keys.length) return [];
  const all = [];
  let [y, m] = keys[0].split("-").map(Number);
  for (let k = keys[0]; k <= keys.at(-1);) {
    all.push([k, out[k] ?? { local: 0, both: 0, remote: 0 }]);
    if (++m > 12) { m = 1; y++; }
    k = y + "-" + String(m).padStart(2, "0");
  }
  return all;
}

const inScope = (m) => tab === "restore" ? picked.has(m) : m <= cutoff();
const sum = (list, key) => list.reduce((n, [m, s]) => n + (inScope(m) ? s[key] : 0), 0);

function notice(text, bad = false) {
  $("notice").hidden = !text; $("notice").textContent = text ?? ""; $("notice").classList.toggle("bad", bad);
}

function render() {
  const list = months();
  const all = list.reduce((t, [, s]) => { for (const k of KEYS) t[k] += s[k]; return t; }, { local: 0, both: 0, remote: 0 });
  $("headline").textContent = st.zalo_found ? `Zalo đang giữ ${gb(all.local + all.both)} ảnh, video và file trên máy` : "Không thấy dữ liệu Zalo trên máy này";
  $("sub").textContent = !st.connected ? "Chưa kết nối Google Drive"
    : st.free != null ? `Lưu tại ${st.folder}, còn trống ${gb(st.free)}` : "Đã kết nối Google Drive";
  $("setup").hidden = st.connected || busy;
  $("signin").hidden = needCode; $("unlock").hidden = !needCode;
  $("place").hidden = !st.connected || busy;
  $("showcode").hidden = !st.connected || busy;
  $("work").hidden = !st.connected || busy;
  $("overview").hidden = !Object.keys(st.overview.accounts).length;

  const size = (a) => Object.values(st.overview.accounts[a]).reduce((n, s) => n + s.local + s.both + s.remote, 0);
  $("accounts").replaceChildren(...Object.keys(st.overview.accounts).sort((a, b) => size(b) - size(a)).map((a) => {
    const b = document.createElement("button"), n = document.createElement("span");
    b.textContent = "Tài khoản …" + a.slice(-4); n.textContent = gb(size(a)); b.append(n);
    b.setAttribute("aria-pressed", !off.has(a)); b.disabled = busy;
    b.onclick = () => { off.has(a) ? off.delete(a) : off.add(a); render(); };
    return b;
  }));

  const max = Math.max(1, ...list.map(([, s]) => s.local + s.both + s.remote));
  $("chart").replaceChildren(...list.map(([m, s]) => {
    const b = document.createElement("button"), total = s.local + s.both + s.remote;
    b.title = `${vm(m)}: ${gb(total)}` + (s.remote ? `, trong đó ${gb(s.remote)} chỉ còn trên Drive` : "");
    b.setAttribute("aria-label", b.title);
    b.classList.toggle("out", st.connected && !inScope(m) && (tab !== "restore" || picked.size > 0));
    if (tab === "restore") b.setAttribute("aria-pressed", picked.has(m));
    b.disabled = busy || !st.connected || tab !== "restore" || !(s.both + s.remote);
    b.onclick = () => { picked.has(m) ? picked.delete(m) : picked.add(m); render(); };
    for (const k of ["remote", "both", "local"]) {
      if (!s[k]) continue;
      const i = document.createElement("i"); i.className = k; i.style.height = `max(2px, ${s[k] / max * 100}%)`; b.append(i);
    }
    return b;
  }));
  $("from").textContent = list.length ? vm(list[0][0]) : ""; $("to").textContent = list.length ? vm(list.at(-1)[0]) : "";

  document.querySelectorAll("[data-tab]").forEach((b) => b.setAttribute("aria-selected", b.dataset.tab === tab));
  $("age").hidden = tab === "restore"; $("export").hidden = tab !== "restore";
  const local = sum(list, "local"), both = sum(list, "both"), remote = sum(list, "remote"), end = vm(cutoff());
  const go = $("go");
  if (tab === "backup") {
    $("explain").textContent = local ? `Tải ${gb(local)} đến hết tháng ${end} lên Drive, rồi đọc lại toàn bộ để đối chiếu. File trên máy được giữ nguyên.` : `Mọi file đến hết tháng ${end} đều đã được sao lưu.`;
    go.textContent = local ? `Sao lưu ${gb(local)}` : "Sao lưu"; go.disabled = !local;
  } else if (tab === "cleanup") {
    $("explain").textContent = both ? `Xóa ${gb(both)} đến hết tháng ${end} đã có bản đối chiếu trên Drive. Tin nhắn vẫn còn, nhưng ảnh và video cũ có thể không xem được trong Zalo cho tới khi khôi phục.` : `Chưa có file nào đến hết tháng ${end} đủ điều kiện để xóa. Hãy sao lưu trước.`;
    go.textContent = both ? `Dọn ${gb(both)}` : "Dọn máy"; go.disabled = !both;
  } else {
    const n = both + remote;
    $("explain").textContent = picked.size ? `Đã chọn ${picked.size} tháng, ${gb(n)} trong kho. ${gb(remote)} hiện không còn trên máy. File đang có sẽ không bị ghi đè.` : "Bấm vào các tháng có màu xanh hoặc xám trên biểu đồ để chọn.";
    go.textContent = "Trả về Zalo"; go.disabled = !remote; $("export").disabled = !n;
  }
}

async function load(online = true) {
  try { st = await invoke("status", { online }); render(); if (st.warning) notice(st.warning, true); }
  catch (e) { notice(String(e), true); }
}

async function run(title, cmd, args, done) {
  busy = true; notice(""); $("ptitle").textContent = title; $("pdetail").textContent = "Đang chuẩn bị…";
  $("bar").removeAttribute("value"); $("stop").disabled = false; $("progress").hidden = false; render();
  let msg = "", bad = false;
  try { msg = done(await invoke(cmd, args)); } catch (e) { msg = String(e); bad = true; }
  busy = false; $("progress").hidden = true;
  await load(); if (msg) notice(msg, bad);
}

const PHASE = { upload: "Đang tải lên", verify: "Đang đối chiếu", clean: "Đang kiểm tra và xóa", restore: "Đang tải về" };
listen("progress", ({ payload: p }) => {
  if (!busy) return;
  $("bar").value = p.total ? p.done / p.total : 0;
  $("pdetail").textContent = `${PHASE[p.phase]} tháng ${vm(p.label)}, ${Math.floor(p.done / Math.max(1, p.total) * 100)}%`;
});

$("stop").onclick = () => { $("stop").disabled = true; $("pdetail").textContent = "Đang dừng…"; invoke("cancel"); };
$("refresh").onclick = () => { if (!busy) { notice(""); load(); } };
$("keep").onchange = render;
document.querySelectorAll("[data-tab]").forEach((b) => b.onclick = () => { tab = b.dataset.tab; render(); });

function showCode(code) {
  $("codetext").textContent = code; $("copy").textContent = "Sao chép"; $("codebox").showModal();
}
$("copy").onclick = async () => {
  try { await navigator.clipboard.writeText($("codetext").textContent); $("copy").textContent = "Đã sao chép"; }
  catch { getSelection().selectAllChildren($("codetext")); $("copy").textContent = "Nhấn Cmd+C"; }
};
$("showcode").onclick = async () => { try { showCode(await invoke("recovery_code")); } catch (e) { notice(String(e), true); } };

let watch = 0;
function placeMsg(text, kind = "") { $("placemsg").textContent = text; $("placemsg").className = kind; }
$("place").onclick = () => { $("placename").textContent = st.folder ?? "Google Drive"; placeMsg(""); $("placebox").showModal(); };
$("closeplace").onclick = () => $("placebox").close();
$("placebox").oncancel = (e) => { if ($("pick").disabled && !watch) e.preventDefault(); };
$("placebox").onclose = () => { clearInterval(watch); watch = 0; $("pick").disabled = false; load(); };
$("pick").onclick = async () => {
  $("pick").disabled = $("closeplace").disabled = true; placeMsg("Đang chờ bạn chọn thư mục, rồi app sẽ chuyển và kiểm tra với Google…");
  try {
    const r = await invoke("choose_place");
    if (r.kind === "cancelled") placeMsg("Chưa thay đổi gì.");
    if (r.kind === "moved") {
      $("placename").textContent = r.path;
      r.confirmed ? placeMsg("✓ Đã đổi nơi lưu thành công. Google Drive đã xác nhận.", "ok")
        : placeMsg("Đã chuyển thư mục trên máy. Google Drive còn đang đồng bộ, bạn chờ một lát rồi mới sao lưu.");
    }
    if (r.kind === "browser") {
      placeMsg("Máy này không có ứng dụng Google Drive của tài khoản đang dùng, nên app đã mở thư mục trong trình duyệt. Bấm vào tên thư mục, chọn Sắp xếp, Di chuyển, chọn chỗ mới rồi bấm nút Di chuyển. App sẽ tự báo ở đây khi xong.");
      $("closeplace").disabled = false;
      watch = setInterval(async () => {
        try {
          if (await invoke("place_parent") === r.parent || !watch) return;
          clearInterval(watch); watch = 0; $("pick").disabled = false;
          placeMsg("✓ Đã đổi nơi lưu thành công. Google Drive đã xác nhận.", "ok");
        } catch { /* mất mạng tạm thời: lần sau thử lại */ }
      }, 4000);
      return;
    }
  } catch (e) { placeMsg(String(e), "bad"); }
  $("pick").disabled = $("closeplace").disabled = false;
};

const login = async () => {
  let code;
  await run("Hãy đăng nhập Google trong trình duyệt", "login", {}, (c) => { code = c; needCode = !c; return c ? "Đã kết nối Google Drive" : ""; });
  if (code) showCode(code);
};
$("login").onclick = login; $("other").onclick = login;
$("unlock").onsubmit = (e) => {
  e.preventDefault();
  run("Đang mở bản sao lưu", "unlock", { code: $("code").value }, () => { needCode = false; $("unlock").reset(); return "Đã kết nối Google Drive"; });
};

const files = (n) => n.toLocaleString("vi") + " file";
$("go").onclick = async () => {
  const base = { accounts: accounts(), until: cutoff() };
  if (tab === "backup") return run("Sao lưu lên Google Drive", "backup", base, (r) => `Đã sao lưu và đối chiếu ${files(r.files)}, ${gb(r.bytes)}`);
  if (tab === "restore") return restore(false);
  $("ctext").textContent = `App sẽ xóa vĩnh viễn ${gb(sum(months(), "both"))} khỏi máy, không qua Thùng rác. Bản trên Google Drive được giữ lại. Mỗi file được so với bản đã sao lưu trước khi xóa.`;
  const d = $("confirm"); d.returnValue = "no"; d.showModal();
  d.onclose = () => { if (d.returnValue === "yes") run("Dọn máy", "cleanup", base, (r) => `Đã giải phóng ${gb(r.bytes)}` + (r.skipped ? `. Giữ lại ${files(r.skipped)} chưa có bản sao lưu khớp` : "")); };
};
const restore = (exp) => run("Khôi phục từ Google Drive", "restore", { accounts: accounts(), months: [...picked], export: exp },
  (r) => r ? `Đã khôi phục ${files(r.files)}, ${gb(r.bytes)}` + (r.existing ? `. Bỏ qua ${files(r.existing)} đã có sẵn` : "") : "");
$("export").onclick = () => restore(true);
load();

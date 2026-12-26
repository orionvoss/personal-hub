import { isNetworkFailure } from "/assets/shared/offline.js";
import { $ } from "/assets/shared/dom.js";
import { createAccess } from "/assets/shared/access.js";

const access = createAccess();
const form = document.querySelector("form"), field = $("login-key");
const [toggle, submit] = form.querySelectorAll("button"), status = form.querySelector("p");
const next = new URLSearchParams(location.search).get("next");
const destinations = ["/", "/calendar", "/finance", "/materials", "/mail", "/probe"];

toggle.onclick = () => {
  field.type = field.type === "password" ? "text" : "password";
  toggle.textContent = field.type === "password" ? "显示" : "隐藏";
};
form.onsubmit = async (event) => {
  event.preventDefault();
  if (submit.disabled) return;
  submit.disabled = true;
  submit.textContent = "登录中…";
  status.textContent = "";
  const key = field.value.trim();
  field.value = "";
  try {
    await access.login(key);
    location.replace(destinations.includes(next) ? next : "/");
  } catch (error) {
    status.textContent = isNetworkFailure(error) ? "无法连接，请检查网络。"
      : error.status === 429 ? "尝试次数过多，请稍后再试。"
      : error.status === 401 || !/^phubk2_[a-f0-9]{64}$/.test(key) ? "登录失败，请核对访问密钥。"
      : "暂时无法登录，请刷新后重试。";
    submit.disabled = false;
    submit.textContent = "登录";
    field.focus();
  }
};
window.addEventListener("pagehide", () => { field.value = ""; });

import { memo } from "react";

// The live monitor updates individual readings in place, preserving focus and disclosures.
export const ProbeLayout = memo(function ProbeLayout() {
  return (
    <>
      <section id="probe-toolbar" className="probe-toolbar" aria-label="探针导航与筛选">
        <div className="probe-toolbar-top">
          <div className="probe-nav-row" role="group" aria-label="探针视图">
            <button type="button" className="probe-nav-btn" data-probe-view="overview" aria-pressed="true">总览</button>
            <button type="button" className="probe-nav-btn" data-probe-view="settings" aria-pressed="false">设置</button>
          </div>
          <div className="probe-toolbar-actions">
            <div id="probe-counts" className="probe-counts" aria-label="在线状态">
              <button type="button" className="probe-count-pill is-active" data-status-filter="all">全部 <strong id="count-total">0</strong></button>
              <button type="button" className="probe-count-pill is-online" data-status-filter="online">在线 <strong id="count-online">0</strong></button>
              <button type="button" className="probe-count-pill is-offline" data-status-filter="offline">离线 <strong id="count-offline">0</strong></button>
            </div>
            <button type="button" id="probe-add-btn" className="primary">添加服务器</button>
          </div>
        </div>
        <div id="probe-filter-row" className="probe-filter-row">
          <label className="probe-filter-field">
            <span>排序</span>
            <select id="probe-sort">
              <option value="order">默认顺序</option>
              <option value="name">名称</option>
              <option value="cpu">CPU</option>
              <option value="mem">内存</option>
              <option value="disk">硬盘</option>
              <option value="telecom">电信延迟</option>
              <option value="status">在线优先</option>
            </select>
          </label>
          <span id="probe-overview-note" className="meta probe-overview-note"></span>
        </div>
      </section>

      <section id="probe-notice" className="probe-notice" role="status" aria-live="polite" hidden></section>

      <section id="view-overview" className="probe-view" aria-label="服务器总览">
        <div id="probe-cards" className="probe-cards"></div>
        <div className="probe-legend probe-history-key" id="probe-history-key" hidden>
          <span>&lt; 200ms</span><span>200–300ms</span><span>≥ 300ms</span><span>超时</span><span>无数据</span>
        </div>
        <div id="probe-empty" className="probe-empty" hidden>
          <h2>暂无服务器</h2>
          <p className="meta">点击「添加服务器」接入远程节点。</p>
        </div>
      </section>

      <section id="view-detail" className="probe-view" aria-label="服务器详情" hidden>
        <div className="probe-detail-header">
          <div className="probe-detail-left">
            <button type="button" id="detail-back">← 返回</button>
            <div className="probe-detail-title">
              <h2 id="detail-name">服务器</h2>
              <p id="detail-subtitle" className="meta"></p>
            </div>
          </div>
          <div className="probe-detail-right">
            <label className="probe-switch-label">
              <span>切换</span>
              <select id="detail-server-switch"></select>
            </label>
            <button type="button" id="detail-edit-btn" disabled>编辑</button>
            <button type="button" id="detail-enroll-btn" hidden disabled>接入凭据</button>
            <button type="button" id="detail-revoke-btn" className="danger" hidden disabled>撤销凭据</button>
            <button type="button" id="detail-delete-btn" className="danger" hidden disabled>移除</button>
          </div>
        </div>
        <div id="detail-tabs" className="probe-detail-tabs" role="tablist" aria-label="详情标签页">
          <button type="button" className="probe-tab-btn" role="tab" data-detail-tab="summary" aria-selected="true">概览</button>
          <button type="button" className="probe-tab-btn" role="tab" data-detail-tab="network" aria-selected="false">网络质量</button>
          <button type="button" className="probe-tab-btn" role="tab" data-detail-tab="traffic" aria-selected="false">流量</button>
          <button type="button" className="probe-tab-btn" role="tab" data-detail-tab="services" aria-selected="false">服务检测</button>
          <button type="button" className="probe-tab-btn" role="tab" data-detail-tab="info" aria-selected="false">信息</button>
        </div>
        <div id="detail-body" className="probe-detail-body"></div>
      </section>

      <section id="view-settings" className="probe-view" aria-label="探针设置" hidden></section>

      <dialog id="server-dialog" className="hub-dialog probe-dialog" aria-labelledby="server-dialog-title">
        <form id="server-form" autoComplete="off">
          <header>
            <h2 id="server-dialog-title">添加服务器</h2>
            <button type="button" id="server-dialog-close">关闭</button>
          </header>
          <input type="hidden" id="srv-mode" defaultValue="create" />
          <input type="hidden" id="srv-id" defaultValue="" />
          <div className="probe-form-grid">
            <label>名称<input id="srv-name" required maxLength={64} placeholder="如：香港 01" /></label>
            <label>ID<input id="srv-custom-id" maxLength={64} placeholder="留空自动生成" /></label>
            <label>地区代码<input id="srv-region-code" maxLength={8} placeholder="HK / JP / US" /></label>
            <label>地区名<input id="srv-region-label" maxLength={32} placeholder="如：香港" /></label>
            <label>排序权重<input id="srv-sort" type="number" min="-9999" max="9999" defaultValue="0" /></label>
          </div>
          <fieldset className="probe-fieldset">
            <legend>流量额度</legend>
            <div className="probe-form-grid">
              <label>月额度 (GiB)<input id="srv-quota-gb" max="1000000" type="number" min="0" step="any" placeholder="留空不限" /></label>
              <label>重置日<input id="srv-reset-day" type="number" min="1" max="31" defaultValue="1" /></label>
              <label>计费口径
                <select id="srv-traffic-mode">
                  <option value="both">双向累计</option>
                  <option value="outbound">仅出站</option>
                  <option value="inbound">仅入站</option>
                </select>
              </label>
            </div>
          </fieldset>
          <fieldset className="probe-fieldset">
            <legend>费用</legend>
            <div className="probe-form-grid">
              <label>周期
                <select id="srv-cycle">
                  <option value="">未填写</option>
                  <option value="monthly">月付</option>
                  <option value="quarterly">季付</option>
                  <option value="semiannual">半年付</option>
                  <option value="annual">年付</option>
                  <option value="biennial">两年付</option>
                  <option value="triennial">三年付</option>
                </select>
              </label>
              <label>单价<input id="srv-price" pattern="[0-9]+([.][0-9]{1,4})?" title="单价最多 4 位小数" maxLength={20} inputMode="decimal" placeholder="周期金额" /></label>
              <label>币种<input id="srv-currency" maxLength={3} defaultValue="USD" placeholder="USD / CNY" /></label>
              <label>到期日<input id="srv-expires-at" type="date" /></label>
            </div>
          </fieldset>
          <label>备注<textarea id="srv-notes" rows={3} maxLength={3004}></textarea></label>
          <p id="server-form-error" className="error" role="alert"></p>
          <footer>
            <button type="button" id="server-dialog-cancel">取消</button>
            <button type="submit" id="server-dialog-submit" className="primary">保存</button>
          </footer>
        </form>
      </dialog>

      <dialog id="enroll-dialog" className="hub-dialog probe-dialog" aria-labelledby="enroll-dialog-title">
        <header>
          <h2 id="enroll-dialog-title">接入远程节点</h2>
          <button type="button" id="enroll-dialog-close">关闭</button>
        </header>
        <div className="probe-enroll-block">
          <label>服务器 ID<input id="enroll-server-id" readOnly /></label>
          <p id="enroll-hint" className="meta"></p>
          <div id="enroll-quick">
            <p className="meta">在目标 Debian 13 x86_64 的 root Bash 中粘贴执行一次，含短时凭证请勿分享。</p>
            <button type="button" id="enroll-copy-cmd" className="primary">复制安装命令</button>
            <label>安装命令<textarea id="enroll-command" autoComplete="off" spellCheck="false" rows={5} readOnly></textarea></label>
          </div>
          <details id="enroll-manual">
            <summary>手动注册令牌</summary>
            <label>24 小时有效<input id="enroll-token" autoComplete="off" readOnly /></label>
            <button type="button" id="enroll-copy-token">复制令牌</button>
          </details>
        </div>
        <p id="enroll-status" className="meta" role="status"></p>
        <footer>
          <button type="button" id="enroll-dialog-done">完成</button>
        </footer>
      </dialog>

      <dialog id="speedtest-dialog" className="hub-dialog probe-dialog" aria-labelledby="speedtest-dialog-title">
        <header>
          <h2 id="speedtest-dialog-title">带宽测速</h2>
          <button type="button" id="speedtest-dialog-close">关闭</button>
        </header>
        <input type="hidden" id="speedtest-server-id" defaultValue="" />
        <p id="speedtest-target" className="meta"></p>
        <p>将使用 Cloudflare 测速端点发起单次测试，最多运行 45 秒，可随时取消。</p>
        <div className="probe-form-grid">
          <label>档位
            <select id="speedtest-preset">
              <option value="small">轻量（下载 25 + 上传 10 MiB）</option>
              <option value="medium">标准（下载 50 + 上传 20 MiB）</option>
            </select>
          </label>
        </div>
        <p id="speedtest-error" className="error" role="alert"></p>
        <footer>
          <button type="button" id="speedtest-cancel">取消</button>
          <button type="button" id="speedtest-confirm" className="primary">开始测速</button>
        </footer>
      </dialog>
    </>
  );
});

// Compose data construction has no DOM, requests, or draft/session state.
export function recipients(value) {
  return value
    .split(/[\n,;]/)
    .map((v) => v.trim())
    .filter(Boolean)
    .map((value) => {
      const match = /^(.*?)\s*<([^<>]+)>$/.exec(value);
      return match
        ? { name: match[1].trim(), address: match[2].trim() }
        : { name: "", address: value };
    });
}

export const formatRecipients = (values) =>
  values.map((v) => (v.name ? v.name + " <" + v.address + ">" : v.address)).join(", ");

export function recipientSummary(draft) {
  return [
    ["to", "收件"],
    ["cc", "抄送"],
    ["bcc", "密送"],
  ]
    .filter(([field]) => draft[field].length)
    .map(([field, label]) => label + "：" + draft[field].map((a) => a.address).join(", "))
    .join("；") || "尚未填写收件人";
}

export function initialDraft({ accountId, mode, message = null, text = "", ownAddress }) {
  const draft = {
    account_id: accountId,
    mode,
    source_message_id: message?.id || null,
    to: [],
    cc: [],
    bcc: [],
    subject: "",
    body_text: "",
    attachments: [],
    tags: [],
    links: [],
  };
  if (message) {
    const m = message.data,
      prefix = mode === "forward" ? "Fwd: " : "Re: ";
    draft.subject = new RegExp("^" + prefix.trim(), "i").test(m.subject)
      ? m.subject
      : prefix + m.subject;
    if (mode !== "forward")
      draft.to = structuredClone(m.reply_to.length ? m.reply_to : m.from ? [m.from] : []);
    if (mode === "reply_all") {
      const own = ownAddress?.toLocaleLowerCase(),
        seen = new Set(draft.to.map((a) => a.address.toLocaleLowerCase()));
      draft.cc = [...m.to, ...m.cc].filter((a) => {
        const key = a.address.toLocaleLowerCase();
        if (key === own || seen.has(key)) return false;
        seen.add(key);
        return true;
      });
    }
    draft.body_text =
      "\n\n--- " +
      (mode === "forward" ? "转发原文" : "原邮件") +
      " ---\n发件人：" +
      (m.from?.address || "") +
      "\n主题：" +
      m.subject +
      "\n\n" +
      text;
    if (mode === "forward")
      draft.attachments = m.attachments
        .filter((a) => a.complete && a.blob && a.byte_length <= 2097152)
        .slice(0, 10)
        .map((a) => ({
          hash: a.blob,
          name: a.name,
          content_type: a.content_type,
          bytes: a.byte_length,
        }));
  }
  return {
    draft,
    omittedAttachments:
      mode === "forward" && !!message && message.data.attachments.length !== draft.attachments.length,
  };
}

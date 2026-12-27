type Job = { id: string; manual?: boolean };
interface Env {
  SPOOL: R2Bucket;
  DELIVERY: Queue<Job>;
  HUB_URL: string;
  HUB_TOKEN: string;
}

const hour = 3_600_000;
const delays = [60, 300, 1200, 3600, 7200, 14400, 28800];

async function receive(message: ForwardableEmailMessage, env: Env) {
  const id = crypto.randomUUID().replaceAll("-", "");
  const envelope = encodeURIComponent(JSON.stringify({
    id, from: message.from, to: message.to, received_ms: Date.now(), size: message.rawSize,
  }));
  // R2 needs a known length. Both the transfer and the durable put must finish
  // inside the email event, before treating the message as received.
  const stream = new FixedLengthStream(message.rawSize);
  await Promise.all([
    message.raw.pipeTo(stream.writable),
    env.SPOOL.put("pending/" + id, stream.readable, { customMetadata: { envelope } }),
  ]);
  try {
    await enqueue(env, id);
  } catch {
    console.warn("Delivery enqueue deferred", id);
  }
}

async function enqueue(env: Env, id: string) {
  await env.DELIVERY.send({ id });
  // Absence of this hint permits a duplicate enqueue, never loss. Write it
  // separately from terminal states so late producers cannot reset a failure.
  await env.SPOOL.put("queued/" + id, "");
}

async function post(env: Env, object: R2ObjectBody, id: string) {
  const url = new URL(env.HUB_URL);
  const envelope = object.customMetadata?.envelope;
  if (url.protocol !== "https:" || !env.HUB_TOKEN || !envelope) throw Error("Invalid delivery configuration");
  const response = await fetch(url, {
    method: "POST",
    redirect: "error",
    signal: AbortSignal.timeout(60_000),
    headers: {
      Authorization: "Bearer " + env.HUB_TOKEN,
      "Content-Type": "message/rfc822",
      "X-Mail-Envelope": envelope,
    },
    body: object.body,
  });
  if (response.status === 200 || response.status === 422) {
    const ack = await response.json<{ id: string; status: string }>();
    if (ack.id === id) {
      if (response.status === 422 && ack.status === "rejected") return "rejected";
      if (response.status === 200 && ["stored", "stored_incomplete", "duplicate"].includes(ack.status)) {
        return "accepted";
      }
    }
  }
  return "http_" + response.status;
}

async function consume(msg: Message<Job>, env: Env) {
  const { id, manual } = msg.body;
  if (!/^[0-9a-f]{32}$/.test(id)) throw Error("Invalid object id");
  const bucket = env.SPOOL;
  const object = await bucket.get("pending/" + id);
  if (!object) {
    await bucket.delete(["failed/" + id, "queued/" + id, "rejected/" + id]);
    return;
  }
  if (await bucket.head("rejected/" + id)) return;
  if (!manual && await bucket.head("failed/" + id)) return;

  let outcome: string;
  try {
    outcome = await post(env, object, id);
  } catch {
    outcome = "transport_or_ack";
  }
  if (outcome === "accepted") {
    await bucket.delete(["pending/" + id, "queued/" + id, "failed/" + id]);
  } else if (outcome === "rejected") {
    // A permanent recipient refusal is not a successful delivery. Quarantine
    // briefly for inspection, then expire it independently of retry failures.
    await bucket.put("rejected/" + id, "recipient");
    await bucket.delete(["failed/" + id, "queued/" + id]);
  } else if (msg.attempts <= delays.length) {
    msg.retry({ delaySeconds: delays[msg.attempts - 1] });
  } else {
    await bucket.put("failed/" + id, outcome);
    console.error("Delivery needs review", id, outcome);
  }
}

// Bound each cron invocation and persist pagination even across long outages.
// Move past individual enqueue failures so one object cannot block the rest.
async function recover(_: ScheduledController, env: Env) {
  const bucket = env.SPOOL;
  const cursor = await (await bucket.get("scan-cursor"))?.text();
  const page = await bucket.list({ prefix: "pending/", cursor, limit: 9 });
  for (const object of page.objects) {
    const id = object.key.slice("pending/".length);
    try {
      const rejected = await bucket.head("rejected/" + id);
      if (rejected) {
        if (Date.now() - rejected.uploaded.getTime() >= 24 * hour) {
          await bucket.delete([object.key, "rejected/" + id, "queued/" + id]);
        }
        continue;
      }
      if (await bucket.head("failed/" + id)) continue;
      const queued = await bucket.head("queued/" + id);
      if (Date.now() - (queued ?? object).uploaded.getTime() >= 24 * hour) {
        await bucket.put("failed/" + id, queued ? "queue_expired" : "enqueue_expired");
      } else if (!queued) {
        await enqueue(env, id);
      }
    } catch {
      console.warn("Recovery deferred", id);
    }
  }
  if (page.truncated) await bucket.put("scan-cursor", page.cursor);
  else if (cursor) await bucket.delete("scan-cursor");
}

export default {
  email: receive,
  async queue(batch, env) {
    for (const msg of batch.messages) await consume(msg, env);
  },
  scheduled: recover,
} satisfies ExportedHandler<Env, Job>;

import test from "node:test";
import assert from "node:assert/strict";
import relay from "../src/index.ts";

// Only emulate bindings and the network. Run the actual event handlers.
globalThis.FixedLengthStream = class extends TransformStream {
  constructor(size) {
    let length = 0;
    super({
      transform(chunk, controller) { length += chunk.length; controller.enqueue(chunk); },
      flush() { assert.equal(length, size); },
    });
  }
};

const bytes = Buffer.concat([Buffer.from("To: hidden@example.test\r\nSubject: 中文\r\n\r\n"), Buffer.of(0, 255, 128)]);
function fixture() {
  const records = new Map(), jobs = [];
  const env = {
    HUB_URL: "https://hub.example.test/mail/inbound/cloudflare",
    HUB_TOKEN: crypto.randomUUID(),
    SPOOL: {
      async put(key, body, options) {
        const value = Buffer.from(await new Response(body).arrayBuffer());
        records.set(key, { key, ...options, uploaded: new Date(), value });
      },
      async get(key) {
        const obj = records.get(key);
        return obj && { ...obj, body: new Response(obj.value).body, text: async () => obj.value.toString() };
      },
      async head(key) { return records.get(key); },
      async delete(keys) { for (const key of [keys].flat()) records.delete(key); },
      async list({ prefix }) { return { objects: [...records.values()].filter(x => x.key.startsWith(prefix)) }; },
    },
    DELIVERY: { async send(job) {
      assert.deepEqual(Object.keys(job), ["id"]);
      assert.ok(records.has("pending/" + job.id));
      jobs.push(job);
    } },
  };
  const email = () => relay.email({
    raw: new Response(bytes).body, rawSize: bytes.length,
    from: "sender@example.test", to: "actual+alias@example.test",
  }, env);
  async function consume(attempts, body = jobs[0]) {
    let delay;
    await relay.queue({ messages: [{ body, attempts, retry(options) { delay = options.delaySeconds; } }] }, env);
    return delay;
  }
  return { env, records, jobs, email, consume };
}

test("persist before return, repair missed enqueue, retry identical binary envelope and require a matching ack", async t => {
  const { env, records, jobs, email, consume } = fixture();
  const send = env.DELIVERY.send;
  env.DELIVERY.send = async () => { throw Error("offline"); };
  await email();
  assert.equal(jobs.length, 0);
  env.DELIVERY.send = send;
  await relay.scheduled({}, env);
  const { id } = jobs[0];
  const key = "pending/" + id;
  assert.deepEqual(records.get(key).value, bytes);
  let attempt = 0;
  const seen = [];
  t.mock.method(globalThis, "fetch", async (url, init) => {
    const meta = JSON.parse(decodeURIComponent(init.headers["X-Mail-Envelope"]));
    seen.push([url.href, init.redirect, init.headers.Authorization, meta, Buffer.from(await new Response(init.body).arrayBuffer())]);
    if (++attempt === 1) throw Error("offline");
    if (attempt === 2) return Response.json({ id: "different", status: "stored" });
    if (attempt === 3) throw new DOMException("ack lost", "TimeoutError");
    return Response.json({ id, status: "duplicate" });
  });
  for (const [i, delay] of [60, 300, 1200].entries()) {
    assert.equal(await consume(i + 1), delay);
    assert.ok(records.has(key));
  }
  await consume(4);
  await consume(1);
  assert.equal(records.size, 0);
  assert.equal(attempt, 4);
  const meta = seen[0][3];
  assert.equal(meta.to, "actual+alias@example.test");
  assert.equal(meta.from, "sender@example.test");
  assert.equal(meta.size, bytes.length);
  assert.equal(meta.id, id);
  for (const row of seen) assert.deepEqual(row, [env.HUB_URL, "error", "Bearer " + env.HUB_TOKEN, meta, bytes]);
});

test("R2 failure cannot be acknowledged and exhausted retries keep the source until manual recovery", async t => {
  const { env, records, jobs, email, consume } = fixture();
  const put = env.SPOOL.put;
  env.SPOOL.put = async () => { throw Error("storage unavailable"); };
  await assert.rejects(email(), /storage unavailable/);
  assert.equal(jobs.length, 0);
  env.SPOOL.put = put;
  await email();
  const { id } = jobs[0];
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response(null, { status: 503 }));
  await consume(8);
  assert.ok(records.has("failed/" + id));
  await relay.scheduled({}, env);
  await consume(1);
  assert.equal(fetch.mock.callCount(), 1);
  assert.ok(records.has("pending/" + id));
  fetch.mock.mockImplementation(async () => Response.json({ id, status: "stored" }));
  await consume(1, { id, manual: true });
  assert.equal(records.size, 0);
});

test("recipient refusals expire separately from undelivered mail", async t => {
  const { records, env, jobs, email, consume } = fixture();
  await email();
  await email();
  await email();
  const [{ id }, other, orphan] = jobs;
  records.get("pending/" + orphan.id).uploaded = new Date(0);
  records.delete("queued/" + orphan.id);
  assert.notEqual(id, other.id);
  t.mock.method(globalThis, "fetch", async () => Response.json({ id, status: "rejected" }, { status: 422 }));
  await consume(1);
  await relay.scheduled({}, env);
  assert.ok(records.has("pending/" + id));
  assert.ok(records.has("failed/" + orphan.id));
  assert.equal(jobs.length, 3);
  records.get("rejected/" + id).uploaded = new Date(0);
  records.get("queued/" + other.id).uploaded = new Date(0);
  await relay.scheduled({}, env);
  assert.ok(!records.has("pending/" + id));
  assert.ok(records.has("pending/" + other.id));
  assert.ok(records.has("failed/" + other.id));
});

// TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
const port = Number(process.argv[2]);

Bun.serve({
  hostname: "127.0.0.1",
  port,
  fetch(request) {
    if (new URL(request.url).pathname === "/json") {
      return new Response(JSON.stringify({ message: "Hello, World!" }), {
        headers: { "content-type": "application/json", server: "bun" },
      });
    }
    return new Response("Hello, World!", {
      headers: { "content-type": "text/plain", server: "bun" },
    });
  },
});

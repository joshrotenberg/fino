// TechEmpower-style server: GET /plaintext and GET /json on 127.0.0.1:PORT.
import http from "node:http";
const port = Number(process.argv[2]);

http
  .createServer((request, response) => {
    let contentType = "text/plain";
    let body = "Hello, World!";
    if (request.url === "/json") {
      contentType = "application/json";
      body = JSON.stringify({ message: "Hello, World!" });
    }
    response.writeHead(200, {
      "content-type": contentType,
      "content-length": Buffer.byteLength(body),
      server: "node",
    });
    response.end(body);
  })
  .listen(port, "127.0.0.1");

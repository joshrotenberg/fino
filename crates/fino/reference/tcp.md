Open TCP connections, with or without TLS, and listen on the local machine.

Every connection belongs to `scope`, which comes from `task.scope`. When the scope ends, Fino closes its connections and listeners. Functions that wait let other tasks in the scope run.

There is no time limit unless you set one. Put `task.with_timeout` around `task.scope`, as the examples do. It also covers name lookup, connecting and the TLS handshake.

A script can have 32 connections and listeners open at the same time.

Most errors have the form `@fino/tcp: KIND: DETAIL`. The kinds that a script meets most are:

- `invalid`: an argument is wrong.
- `dns`: the host name was not found.
- `connect`: no address of the host accepted the connection.
- `tls`: the TLS handshake failed, for example because the certificate is not trusted.
- `read` and `write`: the connection broke.
- `closed`: the script has already closed this connection, its write side or the listener.
- `listen`: the port is in use or not permitted.
- `busy`: 32 connections and listeners are already open.

A script tells these apart by searching the text of the error. There is no separate field for the kind.

## connect

Connects to a server and returns the stream. `host` is a host name or an IP address, and `port` goes from 1 to 65535. For a name with several addresses, Fino tries them in order. `localhost` always means `127.0.0.1`. Write an international host name in Punycode.

With `tls = true`, Fino makes a TLS 1.2 or 1.3 connection and checks the certificate against `host`. It trusts root certificates that are part of Fino and not those of the system. To trust others, set the environment variable `FINO_TCP_CA_FILE` to a PEM file. It replaces the built-in ones. The check cannot be turned off.

TCP carries bytes, not messages: one `write` can arrive in several pieces, and several can arrive as one. Agree on an end mark with the other side, such as a line break, and collect pieces until you see it.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx = host.arguments(...)

-- Returns a function that reads one line at a time, without its line break.
local function lines(stream: tcp.Stream): () -> string?
    local buffer = ""
    return function()
        while true do
            local line, rest = string.match(buffer, "^([^\n]*)\n(.*)$")
            if line ~= nil and rest ~= nil then
                buffer = rest
                return line
            end
            local chunk = stream.read()
            if chunk == nil then
                return nil
            end
            buffer ..= chunk
        end
    end
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local listener = tcp.listen(ctx, scope)
        scope.spawn(function()
            local peer = listener.accept()
            for line in lines(peer) do
                peer.write("you said " .. line .. "\n")
            end
            peer.close()
        end)

        local stream = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
        stream.write("hello\ngoodbye\n")
        stream.shutdown_write()
        for line in lines(stream) do
            print(line)
        end
        stream.close()
        listener.close()

        local ok, message = pcall(function()
            return tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
        end)
        print(ok, string.find(tostring(message), "@fino/tcp: connect:", 1, true) ~= nil)
    end)
end)
```

```text
you said hello
you said goodbye
false	true
```

## listen

Listens on `127.0.0.1` and returns the listener at once. Without `port`, or with 0, the system picks a free port. `listener.address.port` tells you which. Other machines cannot connect, and there is no TLS on this side. Raises when the port is in use.

To serve several clients at the same time, give each one its own task. Use `pcall` there: an error that leaves a task ends the whole scope, and a client that disconnects can cause one.

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx = host.arguments(...)

local function echo(peer: tcp.Stream)
    for chunk in peer.read do
        peer.write(chunk)
    end
end

task.with_timeout(ctx, 10, function()
    task.scope(ctx, function(scope)
        local listener = tcp.listen(ctx, scope)
        scope.spawn(function()
            while true do
                local peer = listener.accept()
                scope.spawn(function()
                    pcall(echo, peer)
                    peer.close()
                end)
            end
        end)

        local first = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
        local second = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
        second.write("two")
        print(second.read())
        first.write("one")
        print(first.read())
        scope.cancel()
    end)
end)
```

```text
two
one
```

## type ConnectOptions

Options for `tcp.connect`. An unknown key is ignored at run time: `{ssl = true}` connects without TLS. `fino check` reports it.

- `tls`: `true` makes a TLS connection. Default `false`.
- `ttl`: how many routers a packet may pass, from 1 to 255. Default: the setting of the system.

## type Stream

An open connection, from `tcp.connect` or `listener.accept`. Its functions work only until the scope ends and only in tasks of that scope. One task can read while another writes. A second `read` or a second `write` at the same time raises an error.

- `local_address`: the address of this side.
- `remote_address`: the address of the other side.
- `read`: waits for data and returns what has arrived, or `nil` when the other side has finished sending or you closed the stream. A piece has at most `size` bytes, from 1 to 16384. Default 16384. Raises when the connection breaks. With TLS, it also raises when the connection ends without the closing message of TLS, because data can be missing.
- `write`: sends all of `data` and waits while the other side is slow. When it returns, the system has the data, but the other side may not have read it. Raises when the connection breaks or the write side is closed.
- `shutdown_write`: tells the other side that you have finished sending. You can still read its answer.
- `close`: closes the connection. You can call it more than once.

## type Address

One end of a connection.

- `ip`: the IP address as text, such as `127.0.0.1`.
- `port`: the port number.

## type Listener

A listening port, from `tcp.listen`.

- `address`: the address and port that it listens on.
- `accept`: waits for the next client and returns its connection. When 32 connections and listeners are open, it waits until one closes. Raises when the listener is closed.
- `close`: stops listening. Connections that you already accepted stay open.

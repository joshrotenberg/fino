use super::fetch::{PRELUDE, passes};

/// Fino allows 32 requests and listeners at once, so a loop of 40 fails at its
/// end if the requests before it were not released.
#[test]
fn a_cancelled_request_releases_its_connection_whatever_the_size_of_the_body() {
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    local served = 0
    scope.spawn(function()
        while true do
            local exchange = server.accept()
            served += 1
            scope.spawn(function()
                if exchange.target == "/silent" then
                    return
                end
                -- The client can be gone already.
                pcall(function()
                    local writer = exchange.respond(200)
                    writer.write(string.rep("x", if exchange.target == "/large" then 400000 else 10))
                    writer.close()
                end)
            end)
        end
    end)

    for _, path in {{"/small", "/large", "/silent"}} do
        for _ = 1, 40 do
            local request = scope.spawn(function()
                http.request(ctx, scope, server.url .. path)
                error("this request was cancelled")
            end)
            assert(request.cancel())
        end
    end
    for _ = 1, 40 do
        local before = served
        local request = scope.spawn(function()
            http.request(ctx, scope, server.url .. "/silent")
        end)
        while served == before do scope.wait(0.001) end
        assert(request.cancel())
    end
    assert(http.fetch(ctx, server.url .. "/large").status == 200)
    scope.cancel()
end)
"#
    ));
}

#[test]
fn a_response_outlives_the_task_that_was_reading_it() {
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    local go_on = task.channel(scope)
    scope.spawn(function()
        local writer = server.accept().respond(200)
        writer.write("first ")
        go_on.next()
        writer.write("second")
        writer.close()
    end)

    local response = http.request(ctx, scope, server.url)
    local text = ""
    local reader = scope.spawn(function()
        while true do
            text ..= assert(response.read())
        end
    end)
    while text == "" do scope.wait(0.001) end
    assert(reader.cancel())
    go_on.send(true)
    for chunk in response.read do text ..= chunk end
    assert(text == "first second", text)
    scope.cancel()
end)
"#
    ));
}

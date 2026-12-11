--!strict
type Settings = {
    title: string,
    enabled: boolean,
    scale: number,
    tags: {string},
    service: {jobs: {{port: number}}},
    quoted: string,
}

return function(encode: (Settings) -> string, decode: (string) -> unknown)
    local settings: Settings = {
        title = "Café",
        enabled = false,
        scale = 2.5,
        tags = {"nightly", "arm64"},
        service = {jobs = {{port = 8080}, {port = 9000}}},
        quoted = 'line 1\n"line 2"',
    }
    local text = encode(settings)
    local config = decode(text) :: Settings
    assert(config.title == settings.title and config.enabled == false and config.scale == 2.5)
    assert(#config.tags == 2 and config.tags[1] == "nightly" and config.tags[2] == "arm64")
    assert(#config.service.jobs == 2 and config.service.jobs[1].port == 8080 and config.service.jobs[2].port == 9000)
    assert(config.quoted == settings.quoted)
    return "configuration round trip"
end

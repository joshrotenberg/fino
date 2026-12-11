--!strict
return function(decode: (string) -> unknown, null: unknown, quoted: string | boolean, location: string): string
    local doc = decode([=[
jobs:
  - name: nightly
    platforms: [macOS, linux]
    enabled: true
    retry: 3
    ratio: 0.5
    label: "true"
flags: [false, null, true]
]=]) :: {jobs: {{name: string, platforms: {string}, enabled: boolean, retry: number, ratio: number, label: string | boolean}}, flags: {unknown}}
    local job = doc.jobs[1]
    assert(job.name == "nightly" and job.platforms[2] == "linux" and job.enabled)
    assert(job.retry == 3 and job.ratio == 0.5 and job.label == quoted)
    assert(doc.flags[1] == false and doc.flags[2] == null and doc.flags[3] == true)
    local ok, err = pcall(decode, "good: true\nnope: [a, }")
    assert(not ok and string.find(tostring(err), location, 1, true))
    return "nested configuration and located parse error"
end

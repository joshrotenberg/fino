--!strict

return {
    tool = {
        name = "select_metrics",
        description = "Echo a selection of file summary metrics.",
        input = {
            type = "object",
            additionalProperties = false,
            properties = {
                metrics = {type = "array", items = {type = "string", enum = {"lines", "words"}}},
                limit = {type = {"integer", "null"}},
            },
        },
    },
    run = function(args: {metrics: {string}?, limit: number?})
        return {metrics = args.metrics, limit = args.limit}
    end,
}

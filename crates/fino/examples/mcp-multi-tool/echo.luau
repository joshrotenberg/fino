--!strict
return {
    tool = {
        name = "echo",
        description = "Return the input text.",
        input = {type = "object", properties = {text = {type = "string"}}, required = {"text"}},
        output = {type = "object", properties = {text = {type = "string"}}, required = {"text"}},
    },
    run = function(args: {text: string}): {text: string}
        return {text = args.text}
    end,
}

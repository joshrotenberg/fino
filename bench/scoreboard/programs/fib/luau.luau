-- fib(32) by naive recursion: function calls, comparisons and additions.
local function fib(n: number): number
    if n < 2 then
        return n
    end
    return fib(n - 1) + fib(n - 2)
end

local started = os.clock()
local result = fib(32)
print(string.format("result=%d seconds=%.6f", result, os.clock() - started))

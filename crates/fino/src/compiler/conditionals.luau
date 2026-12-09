--!strict
local function lower_when(size: number)
    if (size < 2) then
        return unpack({nil, nil, "conditional needs a test"}, 1, 3);
    else
        do
            local reply: any = {2, 3};
            return unpack(reply, 1, 2);
        end
    end
end

local function lower_cond(size_2: number, token_at: any)
    if ((size_2 <= 1) or ((size_2 % 2) == 0)) then
        return unpack({nil, nil, "cond expects test/expression pairs"}, 1, 3);
    else
        do
            local branches = {};
            local fallback = nil;
            local misplaced = nil;
            local index = 2;
            while ((index <= size_2) and (not misplaced)) do
                do
                    local body = (index + 1);
                    if (token_at(index) == ":else") then
                        if (body == size_2) then
                            fallback = body;
                        else
                            misplaced = index;
                        end
                    else
                        table.insert(branches, {index, body});
                    end
                    index = (index + 2);
                end
            end
            if misplaced then
                do
                    local reply_2: any = {nil, misplaced, ":else must come last"};
                    return unpack(reply_2, 1, 3);
                end
            else
                do
                    local reply_3: any = {branches, fallback};
                    return unpack(reply_3, 1, 2);
                end
            end
        end
    end
end

return {when = lower_when, cond = lower_cond};

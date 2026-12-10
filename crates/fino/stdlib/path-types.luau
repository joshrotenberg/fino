--!strict
export type Context = {path: {join: (string, string) -> string}}
export type NormalizeContext = {path: {normalize: (string) -> string}}
export type BasenameContext = {path: {basename: (string) -> string?}}
export type DirnameContext = {path: {dirname: (string) -> string}}
return {}

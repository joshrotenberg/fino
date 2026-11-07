#!/usr/bin/env fino
(assert (= 1 (# arg)) "Usage: textstats FILE")
((. (require :textstats) :run) (. arg 1))

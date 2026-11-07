#!/usr/bin/env fino
(assert (= 0 (# arg)) "test-summary.fnl expects no arguments")
(local tools (require :testing.test_tools))
(local suite (require :testing.summary_tests))
(local summary (require :report.summary))
(tools.check (suite.cases summary.count))

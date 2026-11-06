;; Optional presentation only. No imports, IO, schema inspection, or value coercion.
(fn finite? [value]
  (and (= (type value) :number) (= value value)
       (> value (- math.huge)) (< value math.huge)))
(fn integer? [value] (and (finite? value) (= (% value 1) 0)))
(fn token? [value] (and (= (type value) :string) (<= (# value) 1024)))
(fn named? [value] (and (token? value) (> (# value) 0)))
(fn usage [code]
  (error (setmetatable {:kind :schema-usage : code :path []}
                      {:__tostring (fn [_] (.. "schema-usage: " code))}) 0))

;; Raw, bounded shape checks do not call input metatables or walk sparse ranges.
(fn dense-size [value ceiling]
  (when (= (type value) :table)
    (var count 0)
    (var key (next value))
    (var valid true)
    (while (and (not= key nil) valid)
      (set count (+ count 1))
      (when (or (> count ceiling) (not (integer? key)) (< key 1) (> key ceiling))
        (set valid false))
      (set key (next value key)))
    (when valid
      (for [i 1 count]
        (when (= (rawget value i) nil) (set valid false))))
    (and valid count)))

(fn path-size [path]
  (local count (dense-size path 256))
  (when count
    (var valid true)
    (for [i 1 count]
      (local item (rawget path i))
      (when (not (or (token? item) (and (integer? item) (> item 0))))
        (set valid false)))
    (and valid count)))

(fn read-labels [options]
  (local labels {})
  (when (not= options nil)
    (when (not= (type options) :table) (usage :invalid-diagnostic-options))
    (each [phase entries (values next options)]
      (when (or (and (not= phase :args) (not= phase :returns))
                (not= (type entries) :table))
        (usage :invalid-diagnostic-options))
      (local snapshot {})
      (var count 0)
      (each [slot label (values next entries)]
        (set count (+ count 1))
        (when (or (> count 128) (not (integer? slot)) (< slot 1) (> slot 128)
                  (not (named? label)))
          (usage :invalid-diagnostic-label))
        (tset snapshot slot label))
      (tset labels phase snapshot)))
  labels)

(fn escaped [text]
  (string.gsub text "[%z\1-\31\127-\255\\\"]"
    (fn [char]
      (if (= char "\\") "\\\\"
          (= char "\"") "\\\""
          (string.format "\\x%02x" (string.byte char))))))
(fn identifier? [text] (string.match text "^[A-Za-z_][A-Za-z0-9_-]*$"))
(fn display-token [text]
  (if (identifier? text) text (.. "\"" (escaped text) "\"")))
(fn integer-text [value]
  (if (and math.type (= (math.type value) :integer)) (tostring value)
      (string.format "%.0f" value)))
(fn writer [limit marker]
  (var text "")
  (var stopped false)
  {:add (fn [part]
          (when (not stopped)
            (if (<= (+ (# text) (# part)) limit)
                (set text (.. text part))
                (do (set text (.. (string.sub (.. text part) 1 (- limit (# marker))) marker))
                    (set stopped true)))))
   :done (fn [] text)
   :stopped (fn [] stopped)})

(fn render-path [path count labels]
  (local out (writer 4096 "... [path truncated]"))
  (var start 1)
  (var has-prefix false)
  (local phase (rawget path 1))
  (local slot (rawget path 2))
  (local names (and (= (type phase) :string) (rawget labels phase)))
  (local label (and names (not= slot nil) (rawget names slot)))
  (when label
    (out.add (if (identifier? label) label (.. "[\"" (escaped label) "\"]")))
    (set has-prefix true)
    (set start 3))
  (for [i start count]
    (local key (rawget path i))
    (out.add
      (if (= (type key) :number) (.. "[" (integer-text key) "]")
          (identifier? key) (.. (if has-prefix "." "") key)
          (.. "[\"" (escaped key) "\"]")))
    (set has-prefix true))
  (if (= count 0) "<root>" (out.done)))

(fn path-text [path options]
  (local labels (read-labels options))
  (local count (path-size path))
  (when (not count) (usage :invalid-diagnostic-path))
  (render-path path count labels))

(fn problems-size [problems]
  (local count (dense-size problems 128))
  (when (and count (> count 0))
    (var valid true)
    (for [i 1 count]
      (local problem (rawget problems i))
      (if (not= (type problem) :table) (set valid false)
          (let [bound (rawget problem :limit)
                omitted (rawget problem :key-omitted)]
            (when (not (and (path-size (rawget problem :path))
                            (named? (rawget problem :code))
                            (named? (rawget problem :expected))
                            (or (= bound nil) (finite? bound))
                            (or (= omitted nil) (= (type omitted) :boolean))))
              (set valid false)))))
    (and valid count)))

(local kinds {:schema-validation true :schema-contract true
              :schema-definition true :schema-definition-limit true
              :schema-validation-limit true :schema-contract-limit true
              :schema-usage true})
(fn render-report [report labels count]
  (local kind (rawget report :kind))
  (local contract (= kind :schema-contract))
  (local validation (= kind :schema-validation))
  (local code (rawget report :code))
  (local path (rawget report :path))
  ;; Data fields named args/returns are not function positions.
  (local names (if (or contract (= kind :schema-contract-limit)) labels {}))
  (local problems (rawget report :problems))
  (local blame (rawget report :blame))
  (local role (rawget report :role))
  (local expected (rawget report :expected))
  (local actual (rawget report :actual))
  (local arity (and contract (= code :arity-mismatch)))
  (local out (writer 16384 "\n... diagnostic output truncated"))
  (out.add
    (if validation "invalid data"
        contract (.. "contract violation: " (display-token blame) " at "
                     (render-path path (path-size path) names) " (" role ")")
        (or (= kind :schema-validation-limit) (= kind :schema-contract-limit))
        (.. "validation incomplete: " (display-token code) " at "
            (render-path path (path-size path) names))
        (.. kind ": " (display-token code) " at " (render-path path (path-size path) names))))
  (when arity
    (out.add (.. "\n  expected " (integer-text expected) " values, got "
                 (integer-text actual))))
  (when (and count (not arity))
    (var i 1)
    (while (and (<= i count) (not (out.stopped)))
      (local problem (rawget problems i))
      (local location (rawget problem :path))
      (local bound (rawget problem :limit))
      (out.add (.. "\n  " (render-path location (path-size location) names) ": "
                   (display-token (rawget problem :code)) " (expected "
                   (display-token (rawget problem :expected))
                   (if (not= bound nil) (.. "; limit=" (tostring bound)) "") ")"
                   (if (rawget problem :key-omitted) " [key omitted]" "")))
      (set i (+ i 1))))
  (when (and contract (not arity) (not count))
    (out.add (.. "\n  " (display-token code))))
  (when (and count (rawget report :truncated))
    (out.add "\n  report stopped at the problem limit"))
  (out.done))

(fn format-report [report options]
  (local labels (read-labels options))
  (local kind (and (= (type report) :table) (rawget report :kind)))
  (when (rawget kinds kind)
    (local contract (= kind :schema-contract))
    (local validation (= kind :schema-validation))
    (local code (rawget report :code))
    (local problems (rawget report :problems))
    (local count (and (not= problems nil) (problems-size problems)))
    (local role (rawget report :role))
    (local phase (rawget report :phase))
    (local expected (rawget report :expected))
    (local actual (rawget report :actual))
    (when (and
            (or validation (and (named? code) (path-size (rawget report :path))))
            (or (and (not validation) (= problems nil))
                (and count (= (type (rawget report :truncated)) :boolean)))
            (or (not contract)
                (and (named? (rawget report :blame))
                     (or (= role :caller) (= role :provider))
                     (or (= phase :args) (= phase :returns) (= phase :wrap))
                     (or (not= code :invalid-value) count)
                     (or (not= code :arity-mismatch)
                         (and (integer? expected) (>= expected 0)
                              (integer? actual) (>= actual 0))))))
      (render-report report labels count))))

{:path path-text :format format-report}

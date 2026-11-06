;; Portable schemas. No compiler hooks, host API, IO, or module imports.
(local handles (setmetatable {} {:__mode :k}))
(local registries (setmetatable {} {:__mode :k}))
(local primitives {:string true :boolean true :number true :integer true
                   :nil true :function true})
(local token-limit 1024)
(local arity-limit 128)

(fn copy [value]
  (if (= (type value) :table)
      (let [result {}]
        (each [key child (values next value)]
          (tset result key (copy child)))
        result)
      value))

(fn at [path key]
  ;; Internal paths are dense arrays of string/number segments. Keep a fresh
  ;; snapshot without the generic schema/data copier's recursive scalar calls.
  (local result [])
  (for [i 1 (# path)] (tset result i (. path i)))
  (table.insert result key)
  result)

(fn raise [kind code path]
  (error (setmetatable {: kind : code :path (copy path)}
                      {:__tostring (fn [e] (.. e.kind ": " e.code))}) 0))

(fn bad-definition [code path]
  (raise :schema-definition code path))

(fn finite? [value]
  (and (= (type value) :number) (= value value)
       (< value math.huge) (> value (- math.huge))))

(fn integer? [value]
  (and (finite? value) (= (% value 1) 0)))

(fn step [context path]
  (tset context :work (+ context.work 1))
  (when (> context.work context.limits.max-work)
    (raise context.limit-kind :max-work path)))

(fn check-depth [context depth path]
  (when (> depth context.limits.max-depth)
    (raise context.limit-kind :max-depth path)))

(fn dense-length [value context path]
  (when (not= (type value) :table)
    (bad-definition :expected-sequence path))
  (var count 0)
  (each [key _ (values next value)]
    (step context path)
    (when (not (and (integer? key) (> key 0)))
      (bad-definition :invalid-sequence-key path))
    (set count (+ count 1)))
  (for [i 1 count]
    (step context path)
    (when (= (rawget value i) nil)
      (bad-definition :sequence-hole path)))
  count)

(fn check-options [options allowed context path]
  (when (not= (type options) :table)
    (bad-definition :expected-options path))
  (each [key _ (values next options)]
    (step context path)
    (when (not (rawget allowed key))
      (bad-definition :unknown-option path))))

(fn read-limits [options]
  (local limits {:max-depth 32 :max-work 10000 :max-problems 64})
  (local ceilings {:max-depth 64 :max-work 100000 :max-problems 128})
  (when (not= options nil)
    (when (not= (type options) :table)
      (bad-definition :expected-options []))
    (each [key value (values next options)]
      (when (not= key :registry)
        (local ceiling (rawget ceilings key))
        (when (= ceiling nil) (bad-definition :unknown-option []))
        (when (not (and (integer? value) (>= value 1) (<= value ceiling)))
          (bad-definition :invalid-limit [key]))
        (tset limits key value))))
  limits)

(fn check-name [name path]
  (when (or (not= (type name) :string) (= name ""))
    (bad-definition :expected-reference-name path))
  (when (> (# name) token-limit)
    (raise :schema-definition-limit :max-token-bytes path)))

(fn compile-node [input context depth path]
  (step context path)
  (check-depth context depth path)
  ;; Composing a handle copies and checks its private canonical definition under
  ;; the new operation's limits, rather than trusting public handle fields.
  (local existing (and (= (type input) :table) (rawget handles input)))
  ;; A compiled reference keeps its registry identity when composed. Never
  ;; silently rebind a child handle's names in a different registry.
  (when (and existing existing.registry)
    (when context.building-registry
      (bad-definition :scoped-handle-in-registry path))
    (when (and context.registry (not (rawequal context.registry existing.registry)))
      (bad-definition :registry-conflict path))
    (tset context :registry existing.registry))
  (local form (if existing existing.node.form input))
  (if (= (type form) :string)
      (do (when (not (rawget primitives form))
            (bad-definition :unknown-schema path))
          {:kind form : form})
      (do
        (when (not= (type form) :table)
          (bad-definition :expected-schema path))
        (when (rawget context.active form)
          (bad-definition :cyclic-definition path))
        (tset context.active form true)
        (local form-count (dense-length form context path))
        (local tag (rawget form 1))
        (local node
          (if (or (= tag :string) (= tag :integer))
              (do
                (when (not= form-count 2) (bad-definition :invalid-form path))
                (local options (rawget form 2))
                (local allowed (if (= tag :string) {:min-length true}
                                   {:min true :max true}))
                (check-options options allowed context (at path 2))
                (local normalized {})
                (each [key value (values next options)]
                  (when (not (if (= tag :string)
                                (and (integer? value) (>= value 0))
                                (integer? value)))
                    (bad-definition :invalid-bound (at (at path 2) key)))
                  (tset normalized key value))
                (local minimum (rawget normalized :min))
                (local maximum (rawget normalized :max))
                (when (and minimum maximum (> minimum maximum))
                  (bad-definition :inverted-bounds (at path 2)))
                {:kind tag :options normalized :form [tag normalized]})
              (= tag :enum)
              (do
                (when (< form-count 2) (bad-definition :empty-enum path))
                (local members {})
                (local normalized [:enum])
                (for [i 2 form-count]
                  (step context path)
                  (local value (rawget form i))
                  (local kind (type value))
                  (when (not (or (= kind :string) (= kind :boolean)
                                 (finite? value)))
                    (bad-definition :invalid-enum-value (at path i)))
                  (when (and (= kind :string) (> (# value) token-limit))
                    (raise :schema-definition-limit :max-token-bytes (at path i)))
                  (when (rawget members value)
                    (bad-definition :duplicate-enum-value (at path i)))
                  (tset members value true)
                  (table.insert normalized value))
                {:kind :enum : members :form normalized})
              (= tag :fn)
              (do
                (when (not= form-count 3) (bad-definition :invalid-form path))
                (local signature {:kind :fn :args [] :returns [] :form [:fn]})
                (each [i phase (ipairs [:args :returns])]
                  (local position (+ i 1))
                  (local block (rawget form position))
                  (local block-path (at path position))
                  (local size (dense-length block context block-path))
                  (when (not= (rawget block 1) phase)
                    (bad-definition :invalid-signature block-path))
                  (when (> (- size 1) arity-limit)
                    (raise :schema-definition-limit :max-arity block-path))
                  (local normalized [phase])
                  (for [j 2 size]
                    (local child (compile-node (rawget block j) context (+ depth 1)
                                               (at block-path j)))
                    (table.insert (. signature phase) child)
                    (table.insert normalized child.form))
                  (table.insert signature.form normalized))
                signature)
              (= tag :ref)
              (do
                (when (not= form-count 2) (bad-definition :invalid-form path))
                (local name (rawget form 2))
                (check-name name (at path 2))
                (local reference {:kind :ref : name :form [:ref name]})
                (table.insert context.references {:node reference :path (copy path)})
                reference)
              (= tag :sequence)
              (do
                (when (not= form-count 2) (bad-definition :invalid-form path))
                (local child (compile-node (rawget form 2) context (+ depth 1) (at path 2)))
                {:kind :sequence :element child :form [:sequence child.form]})
              (= tag :record)
              (do
                (when (< form-count 2) (bad-definition :invalid-form path))
                (local options (rawget form 2))
                (check-options options {:closed true} context (at path 2))
                (local closed (rawget options :closed))
                (when (and (not= closed nil) (not= (type closed) :boolean))
                  (bad-definition :expected-boolean (at (at path 2) :closed)))
                (local fields [])
                (local known {})
                (local normalized [:record {:closed (= closed true)}])
                (for [i 3 form-count]
                  (step context path)
                  (local field (rawget form i))
                  (local field-path (at path i))
                  (local size (dense-length field context field-path))
                  (when (and (not= size 2) (not= size 3))
                    (bad-definition :invalid-field field-path))
                  (local key (rawget field 1))
                  (when (not= (type key) :string)
                    (bad-definition :expected-field-name (at field-path 1)))
                  (when (> (# key) token-limit)
                    (raise :schema-definition-limit :max-token-bytes (at field-path 1)))
                  (when (rawget known key)
                    (bad-definition :duplicate-field (at field-path 1)))
                  (local field-options (if (= size 3) (rawget field 2) {}))
                  (check-options field-options {:optional true} context (at field-path 2))
                  (local optional (rawget field-options :optional))
                  (when (and (not= optional nil) (not= (type optional) :boolean))
                    (bad-definition :expected-boolean (at field-path 2)))
                  (local child (compile-node (rawget field size) context (+ depth 1)
                                             (at field-path size)))
                  (table.insert fields {: key :optional (= optional true) :node child})
                  (tset known key true)
                  (table.insert normalized (if optional [key {:optional true} child.form]
                                                [key child.form])))
                {:kind :record :closed (= closed true) : fields : known :form normalized})
              (bad-definition :unknown-schema path)))
        (tset context.active form nil)
        node)))

(fn lookup [schema]
  (local entry (and (= (type schema) :table) (rawget handles schema)))
  (when (not entry) (raise :schema-usage :expected-schema-handle []))
  entry)

(fn add-problem [context path code expected omitted boundary]
  (local problem {:path (copy path) : code : expected})
  (when omitted (tset problem :key-omitted true))
  (when (not= boundary nil) (tset problem :limit boundary))
  (table.insert context.problems problem)
  (when (>= (# context.problems) context.problem-limit)
    (tset context :stopped true)))

(fn byte-before? [left right]
  ;; Lua's native string ordering can depend on locale. Diagnostics use bytes.
  (var position 1)
  (var difference 0)
  (local common (math.min (# left) (# right)))
  (while (and (= difference 0) (<= position common))
    (set difference (- (string.byte left position) (string.byte right position)))
    (set position (+ position 1)))
  (if (= difference 0) (< (# left) (# right)) (< difference 0)))

(fn definition-context [limits]
  {: limits :work 0 :active {} :references [] :limit-kind :schema-definition-limit})

(fn link-references [context definitions]
  ;; Link all names before inspecting aliases, allowing forward and mutual refs.
  (each [_ reference (ipairs context.references)]
    (step context reference.path)
    (local target (rawget definitions reference.node.name))
    (when (= target nil) (bad-definition :unknown-reference reference.path))
    (tset reference.node :target target))
  (local targets [])
  (each [_ reference (ipairs context.references)]
    (local seen {})
    (var target reference.node)
    (var hops 0)
    (while (= target.kind :ref)
      (step context reference.path)
      (when (rawget seen target)
        (bad-definition :unguarded-reference-cycle reference.path))
      (tset seen target true)
      (set hops (+ hops 1))
      (check-depth context hops reference.path)
      (set target target.target))
    (table.insert targets target))
  ;; Collapse alias chains only after every check, keeping costs/order stable.
  (each [i reference (ipairs context.references)]
    (tset reference.node :target (. targets i))))

(fn check-graph [node context depth path seen]
  (step context path)
  (when (not (rawget seen node))
    (check-depth context depth path)
    (tset seen node true)
    (if (= node.kind :ref)
        (check-graph node.target context (+ depth 1) path seen)
        (= node.kind :sequence)
        (check-graph node.element context (+ depth 1) (at path 2) seen)
        (= node.kind :record)
        (each [i field (ipairs node.fields)]
          (check-graph field.node context (+ depth 1) (at path (+ i 2)) seen))
        (= node.kind :fn)
        (each [_ phase (ipairs [:args :returns])]
          (each [i child (ipairs (. node phase))]
            (check-graph child context (+ depth 1) (at (at path phase) i) seen))))))

(fn registry [definitions]
  (when (not= (type definitions) :table)
    (bad-definition :expected-definitions []))
  (local context (definition-context (read-limits nil)))
  (tset context :building-registry true)
  (local names [])
  (each [name _ (values next definitions)]
    (step context [])
    (check-name name [])
    (table.insert names name))
  (table.sort names byte-before?)
  (local nodes {})
  (each [_ name (ipairs names)]
    (tset nodes name (compile-node (rawget definitions name) context 1 [name])))
  (link-references context nodes)
  (local seen {})
  (each [_ name (ipairs names)]
    (check-graph (. nodes name) context 1 [name] seen))
  (local handle (setmetatable {} {:__metatable :finocchio.schema.registry}))
  (tset registries handle nodes)
  handle)

(fn compile-schema [form options]
  (local limits (read-limits options))
  (local context (definition-context limits))
  (local supplied (and options (rawget options :registry)))
  (when (not= supplied nil)
    (when (not (and (= (type supplied) :table) (rawget registries supplied)))
      (bad-definition :expected-registry [:registry]))
    (tset context :registry supplied))
  (local node (compile-node form context 1 []))
  (local definitions (if context.registry (. registries context.registry) {}))
  (link-references context definitions)
  (check-graph node context 1 [] {})
  (local handle (setmetatable {} {:__metatable :finocchio.schema}))
  (tset handles handle {: node : limits
                       :registry (and (> (# context.references) 0) context.registry)})
  handle)

(fn sequence-size [value context path]
  ;; Count stored keys, never Lua's undefined sparse-table length. Report one
  ;; shape problem before element validation; huge indices don't cause huge loops.
  (var count 0)
  (var invalid-key false)
  (each [key _ (values next value)]
    (step context path)
    (if (and (integer? key) (> key 0))
        (set count (+ count 1))
        (set invalid-key true)))
  (if invalid-key
      (do (add-problem context path :invalid-sequence-key :positive-integer-key true) nil)
      (do
        (var i 1)
        (while (and (<= i count) (not= (rawget value i) nil))
          (step context path)
          (set i (+ i 1)))
        (if (<= i count)
            (do (add-problem context (at path i) :sequence-hole :present-element false) nil)
            count))))

(fn check-node [node value context depth path]
  (when (not context.stopped)
    (step context path)
    (check-depth context depth path)
    (local kind node.kind)
    (local structural (or (= kind :record) (= kind :sequence)))
    (local valid-type (if (= kind :integer) (integer? value)
                         (or (= kind :enum) (= kind :ref)) true
                         (= kind :fn) (= (type value) :function)
                         structural (= (type value) :table)
                         (= (type value) kind)))
    (local cyclic (and structural valid-type (rawget context.active value)))
    (when (and structural valid-type (not cyclic))
      (tset context.active value true))
    (if (= kind :ref)
        (check-node node.target value context depth path)
        (not valid-type)
        (let [expected (if (= kind :fn) :function kind)]
          (add-problem context path (.. "expected-" expected) expected false))
        cyclic
        (add-problem context path :cyclic-value :acyclic-value false)
        (= kind :enum)
        (when (not (rawget node.members value))
          (add-problem context path :not-in-enum :enum false))
        (= kind :sequence)
        (let [count (sequence-size value context path)]
          (when count
            (var i 1)
            (while (and (<= i count) (not context.stopped))
              (check-node node.element (rawget value i) context (+ depth 1) (at path i))
              (set i (+ i 1)))))
        (= kind :record)
        (do
          (var i 1)
          (while (and (<= i (# node.fields)) (not context.stopped))
            (local field (. node.fields i))
            (local child (rawget value field.key))
            (local child-path (at path field.key))
            (step context child-path)
            (if (= child nil)
                (when (not field.optional)
                  (add-problem context child-path :missing-field field.node.kind false))
                (check-node field.node child context (+ depth 1) child-path))
            (set i (+ i 1)))
          (when (not context.stopped)
            ;; Keep the full charged scan, but allocate scratch only for keys
            ;; that need individual sorted diagnostics.
            (var unknown nil)
            (var invalid-key false)
            (var oversized-key false)
            (each [key _ (values next value)]
              (step context path)
              (if (not= (type key) :string)
                  (set invalid-key true)
                  (when (and node.closed (not (rawget node.known key)))
                    (if (> (# key) token-limit)
                        (set oversized-key true)
                        (do
                          (when (= unknown nil) (set unknown []))
                          (table.insert unknown key))))))
            (when unknown
              (table.sort unknown byte-before?)
              (var j 1)
              (while (and (<= j (# unknown)) (not context.stopped))
                (add-problem context (at path (. unknown j)) :unknown-field :declared-field false)
                (set j (+ j 1))))
            (when (and oversized-key (not context.stopped))
              (add-problem context path :unknown-field :declared-field true))
            (when (and invalid-key (not context.stopped))
              (add-problem context path :invalid-key-type :string-key true))))
        (when node.options
          (local minimum (rawget node.options :min))
          (local maximum (rawget node.options :max))
          (local min-length (rawget node.options :min-length))
          (if (and min-length (< (# value) min-length))
              (add-problem context path :too-short :min-length false min-length)
              (and minimum (< value minimum))
              (add-problem context path :below-minimum :min false minimum)
              (and maximum (> value maximum))
              (add-problem context path :above-maximum :max false maximum))))
    (when (and structural valid-type (not cyclic))
      (tset context.active value nil))))

(fn inspect [schema value first-only]
  (local entry (lookup schema))
  (local context {:limits entry.limits :work 0 :problems [] :stopped false :active {}
                 :limit-kind :schema-validation-limit
                 :problem-limit (if first-only 1 entry.limits.max-problems)})
  (check-node entry.node value context 1 [])
  (when (> (# context.problems) 0)
    {:kind :schema-validation :problems context.problems :truncated context.stopped}))

(fn validate [schema value] (= (inspect schema value true) nil))
(fn explain [schema value] (inspect schema value false))
(fn assert-value [schema value]
  (local report (explain schema value))
  (when report
    (error (setmetatable report {:__tostring (fn [_] "schema-validation: invalid value")}) 0))
  value)
(fn schema-form [schema] (copy (. (lookup schema) :node :form)))

;; A compiled reference always points directly to a non-reference node.
(fn resolved [node] (if (= node.kind :ref) node.target node))

(fn contract-error [code blame role phase path extra]
  (local report {:kind :schema-contract : code : blame : role : phase :path (copy path)})
  (each [key value (values next extra)] (tset report key value))
  (error (setmetatable report
                      {:__tostring (fn [e] (.. "schema-contract: " e.code " (" e.blame ")"))}) 0))

(fn read-parties [parties]
  (when (not= (type parties) :table)
    (raise :schema-usage :expected-parties []))
  (each [key _ (values next parties)]
    (when (and (not= key :provider) (not= key :caller))
      (raise :schema-usage :unknown-party-option [])))
  (each [_ key (ipairs [:provider :caller])]
    (local value (rawget parties key))
    (when (not (and (= (type value) :string) (> (# value) 0) (<= (# value) token-limit)))
      (raise :schema-usage :invalid-party-label [key])))
  (values (rawget parties :provider) (rawget parties :caller)))

(fn check-contract [node context depth path inside-data seen]
  (step context path)
  (check-depth context depth path)
  (local actual (resolved node))
  (when (and inside-data (= actual.kind :fn))
    (raise :schema-usage :embedded-function-contract path))
  (local visited (if inside-data seen.data seen.boundaries))
  (when (not (rawget visited actual))
    (tset visited actual true)
    (if (= actual.kind :fn)
        (each [_ phase (ipairs [:args :returns])]
          (each [i child (ipairs (. actual phase))]
            (check-contract child context (+ depth 1) (at (at path phase) i) false seen)))
        (= actual.kind :record)
        (each [_ field (ipairs actual.fields)]
          (check-contract field.node context (+ depth 1) (at path field.key) true seen))
        (= actual.kind :sequence)
        (check-contract actual.element context (+ depth 1) (at path 1) true seen))))

;; Explicit bounds avoid relying on # for argument/result tables containing nil.
(local unpack-values (or table.unpack _G.unpack))

(fn wrap-node [signature implementation limits provider caller path depth]
  (when (> depth limits.max-depth)
    (raise :schema-contract-limit :max-depth path))
  (fn boundary [phase ...]
    (local schemas (. signature phase))
    (local count (select "#" ...))
    (local boundary-path (at path phase))
    (local role (if (= phase :args) :caller :provider))
    (local blame (if (= phase :args) caller provider))
    ;; Check arity before allocating the packed values, including excess nils.
    (when (not= count (# schemas))
      (contract-error :arity-mismatch blame role phase boundary-path
                      {:expected (# schemas) :actual count}))
    (local items [...])
    (local context {: limits :work 0 :problems [] :stopped false :active {}
                    :limit-kind :schema-contract-limit :problem-limit limits.max-problems})
    (var i 1)
    (while (and (<= i count) (not context.stopped))
      (check-node (. schemas i) (rawget items i) context 1 (at boundary-path i))
      (set i (+ i 1)))
    (when (> (# context.problems) 0)
      (contract-error :invalid-value blame role phase boundary-path
                      {:problems context.problems :truncated context.stopped}))
    ;; Finish all data checks before introducing wrappers. Containers and all
    ;; other values keep their identity. Only explicit :fn slots are wrapped.
    (for [j 1 count]
      (local child (resolved (. schemas j)))
      (when (= child.kind :fn)
        (step context boundary-path)
        (tset items j
              (wrap-node child (rawget items j) limits
                         (if (= phase :args) caller provider)
                         (if (= phase :args) provider caller)
                         (at boundary-path j) (+ depth 1)))))
    (unpack-values items 1 count))
  (fn finish [...] (boundary :returns ...))
  (fn [...]
    ;; No pcall here: application errors and coroutine suspension pass through.
    ;; Result validation happens after implementation effects, without rollback.
    (finish (implementation (boundary :args ...)))))

(fn wrap [schema implementation parties]
  (local entry (lookup schema))
  (local signature (resolved entry.node))
  (when (not= signature.kind :fn)
    (raise :schema-usage :expected-function-schema []))
  (local (provider caller) (read-parties parties))
  (local context {:limits entry.limits :work 0 :limit-kind :schema-contract-limit})
  (check-contract signature context 1 [] false {:data {} :boundaries {}})
  (when (not= (type implementation) :function)
    (contract-error :expected-function provider :provider :wrap [] {}))
  (wrap-node signature implementation entry.limits provider caller [] 1))

{:schema {:compile compile-schema : registry : validate : explain :assert assert-value :form schema-form}
 :contract {: wrap}}

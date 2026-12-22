; SPDX-License-Identifier: AGPL-3.0-or-later
; Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
;
; Colours for Kotlin, over tree-sitter-kotlin-ng's nodes; that grammar ships no
; highlight query.

[
  "abstract" "actual" "annotation" "as" "by" "catch" "class" "companion" "const"
  "constructor" "crossinline" "data" "do" "dynamic" "else" "enum" "expect" "external"
  "final" "finally" "for" "fun" "get" "if" "import" "in" "infix" "init" "inline"
  "inner" "interface" "internal" "is" "lateinit" "noinline" "object" "open" "operator"
  "out" "override" "package" "private" "protected" "public" "return" "sealed" "set"
  "super" "suspend" "tailrec" "this" "throw" "try" "typealias" "val" "value" "var"
  "vararg" "when" "where" "while"
] @keyword

[(line_comment) (block_comment) (shebang)] @comment
[(string_literal) (multiline_string_literal) (character_literal)] @string
(escape_sequence) @escape
(interpolation) @embedded
[(number_literal) (float_literal)] @number
(label) @label
(annotation) @attribute

(function_declaration (identifier) @function)
(call_expression (identifier) @function)
(user_type (identifier) @type)
(class_declaration (identifier) @type)
(object_declaration (identifier) @type)
(type_alias (identifier) @type)
(package_header (qualified_identifier) @module)
(import (qualified_identifier) @module)

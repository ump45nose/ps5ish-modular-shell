using System;
using System.Collections.Generic;
using System.Text;

namespace ModularShell.Standalone
{
    /// <summary>Valve KeyValues (VDF/ACF) 节点：既可表示字符串值，也可表示嵌套对象块。</summary>
    public sealed class VdfNode
    {
        private readonly List<VdfNode> children;
        private readonly Dictionary<string, VdfNode> lookup;

        public VdfNode(string key, string value)
        {
            Key = key ?? string.Empty;
            Value = value ?? string.Empty;
            IsObject = false;
            children = new List<VdfNode>(0);
            lookup = new Dictionary<string, VdfNode>(StringComparer.OrdinalIgnoreCase);
        }

        public VdfNode(string key, IEnumerable<VdfNode>? childNodes = null)
        {
            Key = key ?? string.Empty;
            Value = null;
            IsObject = true;
            children = new List<VdfNode>();
            lookup = new Dictionary<string, VdfNode>(StringComparer.OrdinalIgnoreCase);
            if (childNodes != null)
            {
                foreach (var child in childNodes)
                    AddChild(child);
            }
        }

        public string Key { get; }
        public string? Value { get; }
        public bool IsObject { get; }
        public IReadOnlyList<VdfNode> Children => children;

        public VdfNode? this[string key] => GetChild(key);

        internal void AddChild(VdfNode child)
        {
            if (child == null)
                return;
            children.Add(child);
            lookup[child.Key] = child;
        }

        /// <summary>大小写不敏感查找直接子节点。</summary>
        public VdfNode? GetChild(string key)
        {
            if (string.IsNullOrEmpty(key))
                return null;
            return lookup.TryGetValue(key, out var node) ? node : null;
        }

        /// <summary>大小写不敏感读取直接子节点的标量字符串值。</summary>
        public string? GetString(string key)
        {
            var child = GetChild(key);
            return child != null && !child.IsObject ? child.Value : null;
        }
    }

    /// <summary>通用 Valve KeyValues (VDF/ACF) 递归解析器，支持转义字符、行注释与嵌套块。</summary>
    public static class VdfParser
    {
        private const int MaxDepth = 64;

        /// <summary>严格解析 VDF/ACF 文本；遇到语法错误或未闭合块时抛出 <see cref="FormatException"/>。</summary>
        public static VdfNode Parse(string content)
        {
            if (content == null)
                throw new ArgumentNullException(nameof(content));

            var reader = new Reader(content, lenient: false);
            return reader.ParseDocument();
        }

        /// <summary>容错解析 VDF/ACF 文本；遇到损坏或未闭合块时安全返回已解析部分并输出诊断告警。</summary>
        public static VdfNode ParseLenient(string content, out IReadOnlyList<string> warnings)
        {
            if (content == null)
            {
                warnings = new[] { "输入内容为空。" };
                return new VdfNode(string.Empty);
            }

            var reader = new Reader(content, lenient: true);
            var root = reader.ParseDocument();
            warnings = reader.Warnings;
            return root;
        }

        /// <summary>尝试严格解析 VDF/ACF 文本。</summary>
        public static bool TryParse(string content, out VdfNode? root, out string? error)
        {
            if (content == null)
            {
                root = null;
                error = "输入内容为空。";
                return false;
            }

            try
            {
                root = Parse(content);
                error = null;
                return true;
            }
            catch (FormatException ex)
            {
                root = null;
                error = ex.Message;
                return false;
            }
        }

        private sealed class Reader
        {
            private readonly string text;
            private readonly bool lenient;
            private readonly List<string> warnings = new List<string>();
            private int pos;
            private int line = 1;
            private int col = 1;

            public Reader(string text, bool lenient)
            {
                this.text = text;
                this.lenient = lenient;
                if (text.Length > 0 && text[0] == '\uFEFF')
                {
                    pos = 1;
                    col = 2;
                }
            }

            public IReadOnlyList<string> Warnings => warnings;

            public VdfNode ParseDocument()
            {
                var root = new VdfNode(string.Empty);
                ParseEntries(root, expectClosingBrace: false, depth: 0);
                return root;
            }

            private void ParseEntries(VdfNode container, bool expectClosingBrace, int depth)
            {
                if (depth > MaxDepth)
                {
                    ReportOrThrow($"VDF 嵌套深度超过上限（{MaxDepth}）。");
                    return;
                }

                while (true)
                {
                    SkipWhitespaceAndComments();
                    if (IsAtEnd())
                    {
                        if (expectClosingBrace)
                            ReportOrThrow($"块 \"{container.Key}\" 缺少闭合大括号 '}}'。");
                        return;
                    }

                    char ch = Peek();
                    if (ch == '}')
                    {
                        Advance();
                        if (!expectClosingBrace)
                        {
                            ReportOrThrow("遇到多余的闭合大括号 '}'。");
                            continue;
                        }
                        return;
                    }

                    if (ch == '{')
                    {
                        ReportOrThrow("遇到缺少键名的起始大括号 '{'。");
                        Advance();
                        if (lenient)
                            continue;
                        return;
                    }

                    string? key = ReadToken();
                    if (key == null)
                        return;

                    SkipWhitespaceAndComments();
                    if (IsAtEnd())
                    {
                        ReportOrThrow($"键 \"{key}\" 缺少对应的值或子块。");
                        return;
                    }

                    char next = Peek();
                    if (next == '}')
                    {
                        ReportOrThrow($"键 \"{key}\" 在闭合大括号前缺少对应的值。");
                        if (expectClosingBrace)
                        {
                            Advance();
                            return;
                        }
                        Advance();
                        continue;
                    }

                    if (next == '{')
                    {
                        Advance();
                        var childObject = new VdfNode(key);
                        container.AddChild(childObject);
                        ParseEntries(childObject, expectClosingBrace: true, depth: depth + 1);
                        SkipOptionalCondition();
                    }
                    else
                    {
                        string? value = ReadToken();
                        if (value == null)
                            return;
                        container.AddChild(new VdfNode(key, value));
                        SkipOptionalCondition();
                    }
                }
            }

            private void SkipOptionalCondition()
            {
                int savedPos = pos;
                int savedLine = line;
                int savedCol = col;

                SkipInlineWhitespace();
                if (!IsAtEnd() && Peek() == '[')
                {
                    Advance();
                    while (!IsAtEnd() && Peek() != ']' && Peek() != '\n' && Peek() != '\r')
                        Advance();
                    if (!IsAtEnd() && Peek() == ']')
                    {
                        Advance();
                        return;
                    }
                }

                pos = savedPos;
                line = savedLine;
                col = savedCol;
            }

            private string? ReadToken()
            {
                if (IsAtEnd())
                    return null;

                return Peek() == '"' ? ReadQuotedString() : ReadUnquotedToken();
            }

            private string ReadQuotedString()
            {
                int startLine = line;
                int startCol = col;
                Advance(); // 跳过起始引号

                var sb = new StringBuilder();
                while (!IsAtEnd())
                {
                    char c = Advance();
                    if (c == '"')
                        return sb.ToString();

                    if (c == '\\')
                    {
                        if (IsAtEnd())
                        {
                            ReportOrThrow($"第 {startLine} 行第 {startCol} 列的字符串在转义符处意外结束。");
                            return sb.ToString();
                        }

                        char escaped = Advance();
                        switch (escaped)
                        {
                            case '\\': sb.Append('\\'); break;
                            case '"': sb.Append('"'); break;
                            case 'n': sb.Append('\n'); break;
                            case 'r': sb.Append('\r'); break;
                            case 't': sb.Append('\t'); break;
                            default:
                                sb.Append('\\');
                                sb.Append(escaped);
                                break;
                        }
                    }
                    else
                    {
                        sb.Append(c);
                    }
                }

                ReportOrThrow($"第 {startLine} 行第 {startCol} 列的引号字符串未闭合。");
                return sb.ToString();
            }

            private string ReadUnquotedToken()
            {
                var sb = new StringBuilder();
                while (!IsAtEnd())
                {
                    char c = Peek();
                    if (char.IsWhiteSpace(c) || c == '{' || c == '}' || c == '"')
                        break;
                    if (c == '/' && pos + 1 < text.Length && text[pos + 1] == '/')
                        break;
                    sb.Append(Advance());
                }
                return sb.ToString();
            }

            private void SkipInlineWhitespace()
            {
                while (!IsAtEnd())
                {
                    char c = Peek();
                    if (c == ' ' || c == '\t')
                        Advance();
                    else
                        break;
                }
            }

            private void SkipWhitespaceAndComments()
            {
                while (!IsAtEnd())
                {
                    char c = Peek();
                    if (char.IsWhiteSpace(c) || c == '\uFEFF')
                    {
                        Advance();
                        continue;
                    }

                    if (c == '/' && pos + 1 < text.Length && text[pos + 1] == '/')
                    {
                        Advance();
                        Advance();
                        while (!IsAtEnd() && Peek() != '\n')
                            Advance();
                        continue;
                    }

                    break;
                }
            }

            private bool IsAtEnd() => pos >= text.Length;
            private char Peek() => text[pos];

            private char Advance()
            {
                char c = text[pos++];
                if (c == '\n')
                {
                    line++;
                    col = 1;
                }
                else
                {
                    col++;
                }
                return c;
            }

            private void ReportOrThrow(string message)
            {
                string full = $"VDF 解析错误（第 {line} 行第 {col} 列）：{message}";
                if (lenient)
                {
                    warnings.Add(full);
                    return;
                }
                throw new FormatException(full);
            }
        }
    }
}

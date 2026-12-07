using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
#if NET8_0_OR_GREATER
using System.Text.Encodings.Web;
using System.Text.Json;
#else
using System.Web.Script.Serialization;
#endif

namespace LocalAssets
{
    /// <summary>每项落盘证据，不以扩展名或URL猜测素材质量。</summary>
    public sealed class MediaRecord
    {
        public string path,kind,url,attribution,sha256,status,codec,frameRate,language;
        public int width,height,audioTracks,sampleRate;
        public long bytes,bitrate,checkedTicks;
        public double duration;
        public int Rank {get{return kind=="background"?MediaFiles.BackgroundRank(width,height):height;}}
    }
    /// <summary>JSON与固定工具调用；仅操作调用者明确提供的缓存或源路径。</summary>
    public static class MediaFiles
    {
#if NET8_0_OR_GREATER
        /// <summary>基于 System.Text.Json 的有界 JSON 编解码器，保持与旧版字典/数组及公开字段语义一致。</summary>
        internal sealed class JsonCodec
        {
            private const int MaxLength = 16 * 1024 * 1024;
            private static readonly JsonSerializerOptions Options = new JsonSerializerOptions
            {
                IncludeFields = true,
                PropertyNameCaseInsensitive = true,
                MaxDepth = 80,
                Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping
            };
            private static readonly JsonDocumentOptions DocumentOptions = new JsonDocumentOptions { MaxDepth = 80 };

            public T Deserialize<T>(string input)
            {
                if (input == null) throw new ArgumentNullException(nameof(input));
                if (input.Length > MaxLength) throw new InvalidDataException("JSON 超过安全长度限制");
                return JsonSerializer.Deserialize<T>(input, Options);
            }

            public object DeserializeObject(string input)
            {
                if (input == null) throw new ArgumentNullException(nameof(input));
                if (input.Length > MaxLength) throw new InvalidDataException("JSON 超过安全长度限制");
                using (var document = JsonDocument.Parse(input, DocumentOptions))
                    return ConvertElement(document.RootElement);
            }

            public string Serialize(object value)
            {
                return JsonSerializer.Serialize(value, typeof(object), Options);
            }

            private static object ConvertElement(JsonElement element)
            {
                switch (element.ValueKind)
                {
                    case JsonValueKind.Object:
                        var map = new Dictionary<string, object>(StringComparer.Ordinal);
                        foreach (var prop in element.EnumerateObject()) map[prop.Name] = ConvertElement(prop.Value);
                        return map;
                    case JsonValueKind.Array:
                        var list = new List<object>();
                        foreach (var item in element.EnumerateArray()) list.Add(ConvertElement(item));
                        return list.ToArray();
                    case JsonValueKind.String: return element.GetString();
                    case JsonValueKind.True: return true;
                    case JsonValueKind.False: return false;
                    case JsonValueKind.Number:
                        if (element.TryGetInt32(out int i32)) return i32;
                        if (element.TryGetInt64(out long i64)) return i64;
                        return element.GetDouble();
                    default: return null;
                }
            }
        }
        /// <summary>构造有界JSON解析器，避免读取任意巨大网络清单。</summary>
        internal static JsonCodec Json(){return new JsonCodec();}
#else
        /// <summary>构造有界JSON解析器，避免读取任意巨大网络清单。</summary>
        internal static JavaScriptSerializer Json(){return new JavaScriptSerializer {MaxJsonLength=16*1024*1024,RecursionLimit=80};}
#endif
        /// <summary>缺文件返回缺省值，损坏文件必须由上层记录故障。</summary>
        internal static T Read<T>(string path,T fallback){return File.Exists(path)?Json().Deserialize<T>(File.ReadAllText(path)):fallback;}
        /// <summary>单写入者提交索引，失败保持原文件与备份。</summary>
        internal static void Save(string path,object value){Directory.CreateDirectory(Path.GetDirectoryName(path));string temp=path+".tmp";File.WriteAllText(temp,Json().Serialize(value),new UTF8Encoding(false));if(File.Exists(path))File.Replace(temp,path,path+".bak");else File.Move(temp,path);}
        /// <summary>流式摘要避免整部4K视频读进托管内存。</summary>
        public static string Hash(string path){using(var stream=File.OpenRead(path))using(var sha=SHA256.Create())return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-","").ToLowerInvariant();}
        /// <summary>16:9容许编码舍入；Hero有独立优先级，不冒充4K全屏。</summary>
        public static int BackgroundRank(int width,int height){if(width<1920||height<1080)return 0;bool wide=Math.Abs(width/(double)height-16.0/9)<.03;if(wide&&width>=3840&&height>=2160)return 4;if(wide&&width>=2560&&height>=1440)return 3;if(width>=3840&&height>=1240)return 2;return wide?1:0;}
        /// <summary>Windows参数按CommandLineToArgvW规则引用，不交给shell展开。</summary>
        internal static string Quote(string value)
        {
            var result=new StringBuilder("\"");int slashes=0;
            foreach(char c in value??""){
                if(c=='\\'){slashes++;continue;}
                result.Append('\\',c=='"'?slashes*2+1:slashes);result.Append(c);slashes=0;
            }
            // 末尾反斜杠翻倍，避免吞掉参数结束引号；空格与Unicode保持原值。
            result.Append('\\',slashes*2);return result.Append('"').ToString();
        }
        /// <summary>隐藏工具进程；同时消费输出，取消/超时终止进程并等待释放文件。</summary>
        internal static string Run(string exe,IEnumerable<string> args,CancellationToken token,int timeout=120000)
        {
            if(!File.Exists(exe))throw new FileNotFoundException("素材工具缺失："+Path.GetFileName(exe));
            var info=new ProcessStartInfo(exe,String.Join(" ",args.Select(Quote))) {UseShellExecute=false,CreateNoWindow=true,WindowStyle=ProcessWindowStyle.Hidden,RedirectStandardOutput=true,RedirectStandardError=true,StandardOutputEncoding=Encoding.UTF8,StandardErrorEncoding=Encoding.UTF8};
            using(var process=Process.Start(info))using(var tree=new ProcessTree(process)){
                var output=process.StandardOutput.ReadToEndAsync();var error=process.StandardError.ReadToEndAsync();var watch=Stopwatch.StartNew();
                while(!process.WaitForExit(100))if(token.IsCancellationRequested||watch.ElapsedMilliseconds>timeout){try{process.Kill();process.WaitForExit();}catch{}token.ThrowIfCancellationRequested();throw new TimeoutException("素材工具超时："+Path.GetFileName(exe));}
                Task.WaitAll(output,error);token.ThrowIfCancellationRequested();
                if(process.ExitCode!=0)throw new IOException(Path.GetFileName(exe)+" 失败："+error.Result.Substring(0,Math.Min(600,error.Result.Length)));
                if(output.Result.Length>16*1024*1024)throw new IOException("素材工具输出过大");return output.Result;
            }
        }
        /// <summary>Windows Job统一拥有yt-dlp及其ffmpeg/Node子进程，取消不能留下后台下载。</summary>
        private sealed class ProcessTree : IDisposable
        {
            [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)] private struct Basic {public long processTime,jobTime;public uint flags;public UIntPtr minimum,maximum;public uint active;public UIntPtr affinity;public uint priority,scheduling;}
            [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)] private struct Io {public ulong readOperations,writeOperations,otherOperations,readBytes,writeBytes,otherBytes;}
            [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)] private struct Limits {public Basic basic;public Io io;public UIntPtr processMemory,jobMemory,peakProcess,peakJob;}
            [System.Runtime.InteropServices.DllImport("kernel32.dll",CharSet=System.Runtime.InteropServices.CharSet.Unicode,SetLastError=true)] private static extern IntPtr CreateJobObject(IntPtr security,string name);
            [System.Runtime.InteropServices.DllImport("kernel32.dll",SetLastError=true)] private static extern bool SetInformationJobObject(IntPtr job,int kind,ref Limits limits,uint size);
            [System.Runtime.InteropServices.DllImport("kernel32.dll",SetLastError=true)] private static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
            [System.Runtime.InteropServices.DllImport("kernel32.dll")] private static extern bool CloseHandle(IntPtr handle);
            private IntPtr handle;
            /// <summary>仅绑定本次启动的进程，关闭句柄时系统终止其整个子进程树。</summary>
            internal ProcessTree(Process process)
            {
                handle=CreateJobObject(IntPtr.Zero,null);var limits=new Limits();limits.basic.flags=0x2000;
                if(handle==IntPtr.Zero||!SetInformationJobObject(handle,9,ref limits,(uint)System.Runtime.InteropServices.Marshal.SizeOf(typeof(Limits)))||!AssignProcessToJobObject(handle,process.Handle)){
                    int error=System.Runtime.InteropServices.Marshal.GetLastWin32Error();try{if(!process.HasExited)process.Kill();}catch{}Dispose();throw new System.ComponentModel.Win32Exception(error,"无法建立可取消的素材工具进程树");
                }
            }
            /// <summary>正常结束或异常路径都释放内核句柄及迟到子进程。</summary>
            public void Dispose(){if(handle!=IntPtr.Zero){CloseHandle(handle);handle=IntPtr.Zero;}}
        }
        /// <summary>字典缺项返回null，版本差异不变成错误的低质量默认URL。</summary>
        internal static object Get(object source,string name){var map=source as Dictionary<string,object>;object value;return map!=null&&map.TryGetValue(name,out value)?value:null;}
        /// <summary>网络标量采用固定文化转换。</summary>
        internal static string Text(object source,string name){return Convert.ToString(Get(source,name),System.Globalization.CultureInfo.InvariantCulture);}
        /// <summary>缺少列表等同无候选，不猜默认地址。</summary>
        internal static IEnumerable<object> Items(object source){return source as object[]??new object[0];}
        /// <summary>可缺省的测量字段不能转换出超范围整数。</summary>
        internal static long Number(object source,string name){long value;return Int64.TryParse(Text(source,name),out value)?value:0;}
        /// <summary>解析真实文件头及ffprobe流，记录缺音轨和低清状态；不修改原文件。</summary>
        public static MediaRecord Probe(string path,string kind,string tools,CancellationToken token)
        {
            token.ThrowIfCancellationRequested();if(!File.Exists(path))throw new FileNotFoundException("素材文件不存在");
            var info=new FileInfo(path);var record=new MediaRecord {path=Path.GetFullPath(path),kind=kind,bytes=info.Length,checkedTicks=DateTime.UtcNow.Ticks,status="accepted"};
            if(kind=="background"||kind=="logo"){
#if NET8_0_OR_GREATER
                using(var stream=File.OpenRead(path)){ProbeImageSize(stream,out record.width,out record.height);}
#else
                using(var stream=File.OpenRead(path))using(var image=System.Drawing.Image.FromStream(stream,false,true)){record.width=image.Width;record.height=image.Height;}
#endif
                if(kind=="background"&&BackgroundRank(record.width,record.height)==0)record.status="low_quality";
            }else{
                var data=Json().DeserializeObject(Run(Path.Combine(tools,"ffprobe.exe"),new[]{"-v","error","-show_streams","-show_format","-of","json",path},token,30000));
                var format=Get(data,"format");record.bitrate=Number(format,"bit_rate");double duration;Double.TryParse(Text(format,"duration"),System.Globalization.NumberStyles.Float,System.Globalization.CultureInfo.InvariantCulture,out duration);record.duration=duration;
                foreach(var stream in Items(Get(data,"streams"))){if(Text(stream,"codec_type")=="video"&&record.width==0){record.width=(int)Number(stream,"width");record.height=(int)Number(stream,"height");record.codec=Text(stream,"codec_name");record.frameRate=Text(stream,"avg_frame_rate");}if(Text(stream,"codec_type")=="audio"){record.audioTracks++;record.sampleRate=(int)Number(stream,"sample_rate");}}
                if(kind=="video"&&(record.width<1920||record.height<1080))record.status="low_quality";
                // 无音轨视频可静音展示，audioTracks=0明确留证，不覆盖低清拒绝状态。
                if(kind=="music"&&(record.audioTracks==0||record.duration<=0))record.status="invalid_audio";
                if(kind=="video"&&record.status=="accepted")Run(Path.Combine(tools,"ffmpeg.exe"),new[]{"-v","error","-xerror","-i",path,"-frames:v","1","-an","-f","null","-"},token,30000);
            }
            record.sha256=Hash(path);return record;
        }
#if NET8_0_OR_GREATER
        /// <summary>纯 C# 解析 PNG、JPEG、BMP、WebP（VP8/VP8L/VP8X）文件头尺寸，损坏或不支持时抛出异常。</summary>
        internal static void ProbeImageSize(Stream stream, out int width, out int height)
        {
            byte[] header = new byte[12];
            int headRead = ReadUpTo(stream, header, 0, header.Length);
            if (headRead < 2) throw new InvalidDataException("图像文件过短");

            // PNG: 89 50 4E 47 0D 0A 1A 0A + IHDR
            if (headRead >= 8 && header[0] == 0x89 && header[1] == 0x50 && header[2] == 0x4E && header[3] == 0x47
                && header[4] == 0x0D && header[5] == 0x0A && header[6] == 0x1A && header[7] == 0x0A)
            {
                byte[] buf = new byte[24];
                Buffer.BlockCopy(header, 0, buf, 0, headRead);
                if (!ReadExact(stream, buf, headRead, 24 - headRead)) throw new InvalidDataException("PNG 文件头不完整");
                uint chunkLen = ReadUInt32BE(buf, 8);
                if (chunkLen < 13 || buf[12] != 0x49 || buf[13] != 0x48 || buf[14] != 0x44 || buf[15] != 0x52)
                    throw new InvalidDataException("PNG 缺少有效 IHDR 块");
                uint w = ReadUInt32BE(buf, 16), h = ReadUInt32BE(buf, 20);
                if (w == 0 || h == 0 || w > int.MaxValue || h > int.MaxValue) throw new InvalidDataException("PNG 尺寸无效");
                width = (int)w; height = (int)h;
                return;
            }

            // BMP: 'B' 'M'
            if (header[0] == 0x42 && header[1] == 0x4D)
            {
                byte[] buf = new byte[26];
                Buffer.BlockCopy(header, 0, buf, 0, headRead);
                if (!ReadExact(stream, buf, headRead, 26 - headRead)) throw new InvalidDataException("BMP 文件头不完整");
                uint dibSize = ReadUInt32LE(buf, 14);
                if (dibSize == 12)
                {
                    width = ReadUInt16LE(buf, 18);
                    height = ReadUInt16LE(buf, 20);
                }
                else if (dibSize >= 40)
                {
                    int rawW = unchecked((int)ReadUInt32LE(buf, 18));
                    int rawH = unchecked((int)ReadUInt32LE(buf, 22));
                    if (rawW <= 0 || rawH == 0 || rawH == int.MinValue) throw new InvalidDataException("BMP 尺寸无效");
                    width = rawW;
                    height = Math.Abs(rawH);
                }
                else throw new InvalidDataException("不支持的 BMP 头格式");
                if (width <= 0 || height <= 0) throw new InvalidDataException("BMP 尺寸无效");
                return;
            }

            // JPEG: FF D8
            if (header[0] == 0xFF && header[1] == 0xD8)
            {
                stream.Position = 2;
                byte[] lenBuf = new byte[2];
                byte[] sofBuf = new byte[5];
                while (true)
                {
                    int b = stream.ReadByte();
                    if (b < 0) throw new InvalidDataException("JPEG 提前结束，未找到帧头");
                    if (b != 0xFF) throw new InvalidDataException("JPEG 标记格式无效");
                    while (b == 0xFF)
                    {
                        b = stream.ReadByte();
                        if (b < 0) throw new InvalidDataException("JPEG 标记截断");
                    }
                    if (b == 0xD9 || b == 0xDA) throw new InvalidDataException("JPEG 未包含有效尺寸帧");
                    if (b == 0x00 || b == 0x01 || (b >= 0xD0 && b <= 0xD8)) continue;
                    if (!ReadExact(stream, lenBuf, 0, 2)) throw new InvalidDataException("JPEG 段长度截断");
                    int segLen = (lenBuf[0] << 8) | lenBuf[1];
                    if (segLen < 2) throw new InvalidDataException("JPEG 段长度无效");
                    bool isSof = b >= 0xC0 && b <= 0xCF && b != 0xC4 && b != 0xC8 && b != 0xCC;
                    if (isSof)
                    {
                        if (segLen < 7 || !ReadExact(stream, sofBuf, 0, 5)) throw new InvalidDataException("JPEG SOF 段不完整");
                        height = (sofBuf[1] << 8) | sofBuf[2];
                        width = (sofBuf[3] << 8) | sofBuf[4];
                        if (width <= 0 || height <= 0) throw new InvalidDataException("JPEG 尺寸无效");
                        return;
                    }
                    long next = stream.Position + (segLen - 2);
                    if (next > stream.Length) throw new InvalidDataException("JPEG 段越界");
                    stream.Position = next;
                }
            }

            // WebP: RIFF....WEBP
            if (headRead == 12 && header[0] == (byte)'R' && header[1] == (byte)'I' && header[2] == (byte)'F' && header[3] == (byte)'F'
                && header[8] == (byte)'W' && header[9] == (byte)'E' && header[10] == (byte)'B' && header[11] == (byte)'P')
            {
                byte[] chunk = new byte[8];
                if (!ReadExact(stream, chunk, 0, 8)) throw new InvalidDataException("WebP 块头不完整");
                uint chunkSize = ReadUInt32LE(chunk, 4);
                string fourCc = Encoding.ASCII.GetString(chunk, 0, 4);
                if (fourCc == "VP8 ")
                {
                    if (chunkSize < 10) throw new InvalidDataException("WebP VP8 块长度无效");
                    byte[] p = new byte[10];
                    if (!ReadExact(stream, p, 0, 10)) throw new InvalidDataException("WebP VP8 数据不完整");
                    if ((p[0] & 1) != 0 || p[3] != 0x9D || p[4] != 0x01 || p[5] != 0x2A)
                        throw new InvalidDataException("WebP VP8 关键帧签名无效");
                    width = (p[6] | (p[7] << 8)) & 0x3FFF;
                    height = (p[8] | (p[9] << 8)) & 0x3FFF;
                }
                else if (fourCc == "VP8L")
                {
                    if (chunkSize < 5) throw new InvalidDataException("WebP VP8L 块长度无效");
                    byte[] p = new byte[5];
                    if (!ReadExact(stream, p, 0, 5)) throw new InvalidDataException("WebP VP8L 数据不完整");
                    if (p[0] != 0x2F) throw new InvalidDataException("WebP VP8L 签名无效");
                    uint bits = (uint)(p[1] | (p[2] << 8) | (p[3] << 16) | (p[4] << 24));
                    width = (int)(bits & 0x3FFF) + 1;
                    height = (int)((bits >> 14) & 0x3FFF) + 1;
                }
                else if (fourCc == "VP8X")
                {
                    if (chunkSize < 10) throw new InvalidDataException("WebP VP8X 块长度无效");
                    byte[] p = new byte[10];
                    if (!ReadExact(stream, p, 0, 10)) throw new InvalidDataException("WebP VP8X 数据不完整");
                    width = (p[4] | (p[5] << 8) | (p[6] << 16)) + 1;
                    height = (p[7] | (p[8] << 8) | (p[9] << 16)) + 1;
                }
                else throw new InvalidDataException("不支持的 WebP 块类型：" + fourCc);
                if (width <= 0 || height <= 0) throw new InvalidDataException("WebP 尺寸无效");
                return;
            }

            throw new InvalidDataException("不支持或损坏的图像文件");
        }

        private static int ReadUpTo(Stream stream, byte[] buffer, int offset, int count)
        {
            int total = 0;
            while (total < count)
            {
                int read = stream.Read(buffer, offset + total, count - total);
                if (read <= 0) break;
                total += read;
            }
            return total;
        }

        private static bool ReadExact(Stream stream, byte[] buffer, int offset, int count)
        {
            return ReadUpTo(stream, buffer, offset, count) == count;
        }

        private static uint ReadUInt32BE(byte[] b, int o) { return ((uint)b[o] << 24) | ((uint)b[o + 1] << 16) | ((uint)b[o + 2] << 8) | b[o + 3]; }
        private static uint ReadUInt32LE(byte[] b, int o) { return b[o] | ((uint)b[o + 1] << 8) | ((uint)b[o + 2] << 16) | ((uint)b[o + 3] << 24); }
        private static int ReadUInt16LE(byte[] b, int o) { return b[o] | (b[o + 1] << 8); }
#endif
    }
}

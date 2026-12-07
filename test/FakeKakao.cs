// 자동 점검용 가짜 카톡. Ctrl+T로 파일 선택 창이 열립니다.
// 확인 거래처 방은 고른 뒤 확인 창이 한 번 더 뜨고, 나머지는 바로 전송합니다.
using System; using System.IO; using System.Text; using System.Windows.Forms;
class Room : Form {
  public Room(string name, string log, int x, bool ask) {
    Text = name; Width = 330; Height = 420; StartPosition = FormStartPosition.Manual; Left = x; Top = 30;
    var t = new RichTextBox { Dock = DockStyle.Bottom, Height = 90 }; Controls.Add(t);
    t.KeyDown += (s, e) => {
      if (!e.Control || e.KeyCode != Keys.T) return;
      e.Handled = e.SuppressKeyPress = true;
      BeginInvoke(new Action(() => {
        using (var d = new OpenFileDialog { Multiselect = true }) {
          if (d.ShowDialog(this) != DialogResult.OK) return;
          if (ask) {
            var c = new Form { Text = "파일 전송", Width = 260, Height = 140, StartPosition = FormStartPosition.CenterParent };
            var ok = new Button { Text = "전송", DialogResult = DialogResult.OK, Dock = DockStyle.Bottom }; c.Controls.Add(ok); c.AcceptButton = ok;
            if (c.ShowDialog(this) != DialogResult.OK) return;
          }
          File.AppendAllText(log, name + "=" + string.Join("|", d.FileNames) + "\r\n", Encoding.UTF8);
        }
      }));
    };
  }
}
class Program {
  [STAThread] static void Main(string[] a) { new Room("다른 거래처", a[0], 10, false).Show(); new Room("테스트 거래처", a[0], 340, false).Show(); new Room("확인 거래처", a[0], 670, true).Show(); new Form { Text = "카카오톡", Width = 300, Height = 200 }.Show(); Application.Run(); }
}

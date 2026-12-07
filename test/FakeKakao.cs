// 자동 점검용 가짜 카톡: 채팅방 창 두 개, Ctrl+V 하면 확인 창이 뜨고 Enter를 누르면 기록합니다.
using System; using System.IO; using System.Linq; using System.Text; using System.Windows.Forms;
class Room : Form {
  public Room(string name, string log, int x) {
    Text = name; Width = 380; Height = 420; StartPosition = FormStartPosition.Manual; Left = x; Top = 40;
    var t = new RichTextBox { Dock = DockStyle.Bottom, Height = 90 }; Controls.Add(t);
    t.KeyDown += (s, e) => {
      if (!(e.Control && e.KeyCode == Keys.V) || !Clipboard.ContainsFileDropList()) return;
      e.Handled = e.SuppressKeyPress = true;
      var files = string.Join("|", Clipboard.GetFileDropList().Cast<string>());
      BeginInvoke(new Action(() => {
        var d = new Form { Text = "파일 전송", Width = 260, Height = 140, StartPosition = FormStartPosition.CenterParent };
        var ok = new Button { Text = "전송", DialogResult = DialogResult.OK, Dock = DockStyle.Bottom }; d.Controls.Add(ok); d.AcceptButton = ok;
        if (d.ShowDialog(this) == DialogResult.OK) File.AppendAllText(log, name + "=" + files + "\r\n", Encoding.UTF8);
      }));
    };
  }
}
class Program {
  [STAThread] static void Main(string[] a) { new Room("다른 거래처", a[0], 20).Show(); new Room("테스트 거래처", a[0], 420).Show(); new Form { Text = "카카오톡", Width = 300, Height = 300 }.Show(); Application.Run(); }
}

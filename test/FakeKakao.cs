// 자동 점검용 가짜 카톡. Ctrl+V는 받지 않습니다.
// dialog 방: Ctrl+T로 파일 선택 창이 열리고 고르면 바로 전송 / drop 방: 끌어다 놓으면 확인 창이 뜨고 Enter를 누르면 전송
using System; using System.IO; using System.Text; using System.Windows.Forms;
class Room : Form {
  string log; void Save(string[] f) { File.AppendAllText(log, Text + "=" + string.Join("|", f) + "\r\n", Encoding.UTF8); }
  public Room(string name, string log, int x, bool dialog) {
    this.log = log; Text = name; Width = 330; Height = 420; StartPosition = FormStartPosition.Manual; Left = x; Top = 30;
    var t = new RichTextBox { Dock = DockStyle.Bottom, Height = 90 }; Controls.Add(t);
    t.KeyDown += (s, e) => {
      if (!e.Control || e.KeyCode != Keys.T || !dialog) return;
      e.Handled = e.SuppressKeyPress = true;
      BeginInvoke(new Action(() => { using (var d = new OpenFileDialog { Multiselect = true }) if (d.ShowDialog(this) == DialogResult.OK) Save(d.FileNames); }));
    };
    if (dialog) return;
    AllowDrop = true; DragEnter += (s, e) => e.Effect = DragDropEffects.Copy;
    DragDrop += (s, e) => { var f = (string[])e.Data.GetData(DataFormats.FileDrop); BeginInvoke(new Action(() => {
      var d = new Form { Text = "파일 전송", Width = 260, Height = 140, StartPosition = FormStartPosition.CenterParent };
      var ok = new Button { Text = "전송", DialogResult = DialogResult.OK, Dock = DockStyle.Bottom }; d.Controls.Add(ok); d.AcceptButton = ok;
      Activate(); if (d.ShowDialog(this) == DialogResult.OK) Save(f);
    })); };
  }
}
class Program {
  [STAThread] static void Main(string[] a) { new Room("다른 거래처", a[0], 10, true).Show(); new Room("테스트 거래처", a[0], 340, true).Show(); new Room("끌기 거래처", a[0], 670, false).Show(); new Form { Text = "카카오톡", Width = 300, Height = 200 }.Show(); Application.Run(); }
}

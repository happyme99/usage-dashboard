# usage

Claude Code · Codex CLI · NVIDIA GPU 사용량을 한 화면에서.

![usage 대시보드 미리보기](docs/preview.png)

*실제 터미널 렌더링에 예시 데이터를 사용한 화면.*

## 실행

Linux · Python 3.10+ · [uv](https://docs.astral.sh/uv/getting-started/installation/) · Git 필요. Claude·Codex는 각 CLI에 로그인한 계정을 사용합니다. GPU 조회에는 NVIDIA 드라이버가 필요합니다.

아래 한 줄로 설치와 실행이 자동 진행됩니다.

```sh
uvx --from git+https://github.com/happyme99/usage-dashboard.git usage
```

`usage` 명령으로 계속 사용하려면 한 번 설치합니다.

```sh
uv tool install git+https://github.com/happyme99/usage-dashboard.git
```

## 사용

- 5시간·주간 한도, KST 리셋 시각, 토큰 사용량
- GPU 사용률·VRAM·온도·전력·사용자
- GPU·로컬 로그 기본 2초마다 갱신, 한도 API는 약 60초 간격
- `r` 새로고침 · `m` 사용/잔여 전환 · `t` 기간 전환 · `j/k` 스크롤 · `q` 종료

```sh
usage --left           # 잔여 한도
usage -i 5             # 5초마다 갱신
usage --once           # 한 번 출력
usage --offline        # 로컬 로그만 조회
usage --json           # JSON 출력
```
